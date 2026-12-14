import { test } from "node:test";
import assert from "node:assert/strict";
import { failedCheck, pullRequest } from "../test/fixtures.ts";
import {
  branchStatusText,
  checksSignature,
  checkTone,
  closingIssues,
  deleteBranchProblem,
  failedStepText,
  mergeProblem,
  refusedReview,
  retryTargets,
  reviewProblem,
  sentOutcome,
  sentWrite,
  sortChecks,
  type WriteItem,
} from "./pr-detail.ts";

test("a failed Actions check names its step; an external status and a missing step read differently", () => {
  assert.deepEqual(failedStepText(failedCheck("h")), { steps: ["Run cargo test"], note: null });
  const external = failedCheck("h", {
    kind: "status_context",
    provider: "Vercel",
    actions_job: null,
    step_info: { kind: "NotApplicableExternal" },
    retry_capability: { kind: "Unsupported" },
  });
  assert.deepEqual(failedStepText(external), { steps: [], note: "Reported by Vercel; see its page." });
  assert.equal(failedStepText(failedCheck("h", { step_info: { kind: "MissingSteps" } })).note, "The job reported no failed step.");
  assert.equal(failedStepText(failedCheck("h", { step_info: { kind: "Pending" } })).note, "Looking up the failed step…");
  assert.deepEqual(retryTargets([external]), []);
});

test("jobs of one run share one retry; a passed check offers none", () => {
  const second = failedCheck("h", { context_key: "check_run:556", name: "CI / lint" });
  const passed = failedCheck("h", { context_key: "check_run:557", conclusion: "success" });
  assert.deepEqual(retryTargets([failedCheck("h"), second, passed]), [{ kind: "ActionsRun", run_id: "20123456789" }]);
  assert.equal(checkTone(passed), "success");
  assert.deepEqual(sortChecks([passed, second]).map((c) => c.name), ["CI / lint", "CI / test"]);
});

test("reviews need text to request changes and are refused on the viewer's own PR", () => {
  const theirs = pullRequest(1);
  assert.equal(reviewProblem(theirs, "kuxyy", "Approve", ""), null);
  assert.equal(reviewProblem(theirs, "kuxyy", "RequestChanges", "  "), "Say what to change.");
  const mine = pullRequest(2, { author: { login: "kuxyy", avatar_url: "", is_bot: false } });
  assert.equal(reviewProblem(mine, "KUXYY", "Approve", "ok"), "You cannot approve your own pull request.");
  assert.equal(reviewProblem(mine, "kuxyy", "RequestChanges", "no"), "You cannot request changes on your own pull request.");
});

test("merge and branch delete say why not", () => {
  assert.equal(mergeProblem(pullRequest(1)), null);
  assert.equal(mergeProblem(pullRequest(1, { is_draft: true })), "Mark it ready for review first.");
  assert.equal(mergeProblem(pullRequest(1, { state: "merged" })), "Already merged.");
  assert.equal(deleteBranchProblem(pullRequest(1)), "Delete the branch once the pull request is merged.");
  assert.equal(deleteBranchProblem(pullRequest(1, { state: "merged" })), null);
  assert.equal(deleteBranchProblem(pullRequest(1, { state: "merged", is_head_default_branch: true })), "The source is the default branch.");
});

test("the viewer's refused review is found to edit again", () => {
  const review = (id: string, login: string, refused: boolean) => ({
    node_id: id,
    pr_id: "PR_1",
    author: { login, avatar_url: "", is_bot: false },
    state: "changes_requested",
    body: `Body ${id}`,
    commit_oid: "sha",
    submitted_at: "2026-12-12T11:00:00Z",
    write: refused ? ({ state: "Rejected", reason: "Not allowed" } as const) : null,
  });
  assert.equal(refusedReview([review("a", "kuxyy", true), review("b", "other", true)], "kuxyy")?.node_id, "a");
  assert.equal(refusedReview([review("a", "kuxyy", false)], "kuxyy"), undefined);
});

test("the issues a PR closes are named by number and title, never by GitHub's id", () => {
  const issues = new Map([
    ["I_1", { repo: "kuxyy/pard", number: 1, title: "Fix the sync loop" }],
    ["I_9", { repo: "kuxyy/site", number: 9, title: "Docs" }],
  ]);
  const pr = { repo: "kuxyy/pard", closing_issue_ids: ["I_1", "I_9", "I_x"] };
  assert.deepEqual(closingIssues(pr, (id) => issues.get(id)), [
    { id: "I_1", key: "kuxyy/pard#1", label: "#1", title: "Fix the sync loop" },
    { id: "I_9", key: "kuxyy/site#9", label: "kuxyy/site#9", title: "Docs" },
    { id: "I_x", key: "I_x", label: "an issue outside your sources", title: null },
  ]);
});
test("merge says why not for a conflict, a pending write and a closed PR; unknown eligibility is left to GitHub", () => {
  assert.equal(mergeProblem(pullRequest(1, { merge_eligibility: "conflicting" })), "The branch has conflicts.");
  assert.equal(mergeProblem(pullRequest(1, { write: { state: "Pending" } })), "A change to it is being sent.");
  assert.equal(mergeProblem(pullRequest(1, { state: "closed", group: null })), "The pull request is closed.");
  // Unknown is not a refusal: the merge carries the head precondition and GitHub decides.
  assert.equal(mergeProblem(pullRequest(1, { merge_eligibility: "unknown", group: "WaitingForReview" })), null);
  // A refused write does not block another try.
  assert.equal(mergeProblem(pullRequest(1, { write: { state: "Rejected", reason: "Policy" } })), null);
});

const item = (node_id: string, body: string, own = true, write: WriteItem["write"] = null): WriteItem => ({ node_id, body, own, write });

test("a sent comment waits under its local id, then is taken or refused; an older one with its text is not its answer", () => {
  const older = item("IC_1", "Looks right");
  const sent = sentWrite("local-1", "Looks right", [older], null);
  // The detail on screen when it was sent: nothing tells yet.
  assert.deepEqual(sentOutcome(sent, [older], null), { outcome: "waiting", seen: false });
  // Queued: shown under its local id.
  const queued = sentOutcome(sent, [older, item("local-1", "Looks right", true, { state: "Pending" })], null);
  assert.deepEqual(queued, { outcome: "waiting", seen: true });
  const seen = { ...sent, seen: true };
  // Taken: GitHub's comment replaced the local one.
  assert.equal(sentOutcome(seen, [older, item("IC_2", "Looks right")], null).outcome, "confirmed");
  // Refused: dropped from the list and the PR carries the refusal.
  assert.equal(sentOutcome(seen, [older], "Comment is too long").outcome, "refused");
  // Refused before it was ever seen queued.
  assert.equal(sentOutcome(sent, [older], "Comment is too long").outcome, "refused");
  // Refused while still listed.
  assert.equal(sentOutcome(sent, [item("local-1", "x", true, { state: "Rejected" })], null).outcome, "refused");
  // A refusal from before it was sent, and no new item: kept as refused so the text is not lost.
  const afterOldRefusal = { ...sentWrite("local-2", "Again", [], "Old reason"), seen: true };
  assert.equal(sentOutcome(afterOldRefusal, [], "Old reason").outcome, "refused");
  assert.equal(sentOutcome(afterOldRefusal, [item("IC_9", "Again")], "Old reason").outcome, "confirmed");
  // Someone else's comment with the same text is not the answer.
  assert.equal(sentOutcome(sent, [older, item("IC_3", "Looks right", false)], null).outcome, "waiting");
});

test("the retry signature changes when a Reader sees new results on the same head", () => {
  const before = checksSignature("h", [failedCheck("h")]);
  assert.equal(checksSignature("h", [failedCheck("h")]), before);
  assert.notEqual(checksSignature("h", [failedCheck("h", { updated_at: "2026-12-12T11:45:00Z" })]), before);
  assert.notEqual(checksSignature("h2", [failedCheck("h")]), before);
});

test("the branch column says whether the source merges cleanly, and what became of it after", () => {
  assert.equal(branchStatusText(pullRequest(1)), "No conflicts");
  assert.equal(branchStatusText(pullRequest(2, { merge_eligibility: "conflicting" })), "Has conflicts");
  assert.equal(branchStatusText(pullRequest(3, { merge_eligibility: "unknown" })), "Checking for conflicts");
  assert.equal(branchStatusText(pullRequest(4, { state: "merged" })), "Merged");
  assert.equal(branchStatusText(pullRequest(5, { state: "merged", head_branch_deleted: true })), "Branch deleted");
  assert.equal(branchStatusText(pullRequest(6, { state: "closed" })), "Closed");
});
