import { test } from "node:test";
import assert from "node:assert/strict";
import { applyFetched, loadStore, prByKey, pullRequestsOfIssue } from "../store/store.ts";
import { pullRequest } from "../test/fixtures.ts";
import {
  agentLogins,
  authorClass,
  checkSummary,
  filterChoices,
  groupPullRequests,
  NO_PR_FILTERS,
  reviewSummary,
  rowOrder,
} from "./pr-list.ts";

const snapshot = (prs: ReturnType<typeof pullRequest>[]) => ({
  issues: [],
  project_items: [],
  projects: [],
  comments: [],
  pull_requests: prs,
});

test("the viewer wins over an agent on the same account, then bots and known agents are agents", () => {
  const mine = pullRequest(1, { author: { login: "kuxyy", avatar_url: "", is_bot: false } });
  assert.equal(authorClass(mine, "kuxyy", ["kuxyy"]), "viewer");
  assert.equal(authorClass(pullRequest(2), "kuxyy", []), "agent");
  const named = pullRequest(3, { author: { login: "Codex-Runner", avatar_url: "", is_bot: false } });
  assert.equal(authorClass(named, "kuxyy", ["codex-runner"]), "agent");
  assert.equal(authorClass(named, "kuxyy", []), "other");
});

test("open PRs show in the engine's group, in the list's order, newest first; closed ones in none", () => {
  const prs = [
    pullRequest(1, { group: "ReadyToMerge" }),
    pullRequest(2, { group: "Draft", is_draft: true }),
    pullRequest(3, { group: "WaitingForReview", updated_at: "2026-12-12T09:00:00Z" }),
    pullRequest(4, { group: "WaitingForReview", updated_at: "2026-12-12T12:00:00Z" }),
    pullRequest(5, { group: null, state: "merged" }),
    pullRequest(6, { group: "FailingChecks", check_rollup: "failure", review_decision: "approved" }),
  ];
  const groups = groupPullRequests(prs, NO_PR_FILTERS, "kuxyy", []);
  assert.deepEqual(
    groups.map((g) => [g.title, g.prs.map((p) => p.number)]),
    [
      ["Draft", [2]],
      ["Waiting for review", [4, 3]],
      ["Failing checks", [6]],
      ["Ready to merge", [1]],
    ],
  );
  assert.deepEqual(rowOrder(groups), ["kuxyy/pard#2", "kuxyy/pard#4", "kuxyy/pard#3", "kuxyy/pard#6", "kuxyy/pard#1"]);
  // A failing check wins, but the review summary still shows the approval.
  const failing = prs[5];
  assert.ok(failing);
  assert.equal(reviewSummary(failing), "Approved");
  assert.equal(checkSummary(failing).tone, "failure");
});

test("filters by author class, repository, label and text", () => {
  const mine = pullRequest(1, { author: { login: "kuxyy", avatar_url: "", is_bot: false }, title: "Fix the sync" });
  const other = pullRequest(2, { repo: "kuxyy/other", labels: [{ name: "bug", color: "d73a4a" }] });
  const prs = [mine, other];
  const numbers = (f: Partial<typeof NO_PR_FILTERS>) =>
    rowOrder(groupPullRequests(prs, { ...NO_PR_FILTERS, ...f }, "kuxyy", []));
  assert.deepEqual(numbers({ author: "viewer" }), ["kuxyy/pard#1"]);
  assert.deepEqual(numbers({ author: "agent" }), ["kuxyy/other#2"]);
  assert.deepEqual(numbers({ repo: "kuxyy/other" }), ["kuxyy/other#2"]);
  assert.deepEqual(numbers({ label: "BUG" }), ["kuxyy/other#2"]);
  assert.deepEqual(numbers({ text: "sync fix" }), ["kuxyy/pard#1"]);
  assert.deepEqual(filterChoices(prs), { repos: ["kuxyy/other", "kuxyy/pard"], labels: ["bug"] });
  assert.deepEqual(agentLogins(prs, ["Codex"]), ["codex", "octo-agent[bot]"]);
});

test("a fetch patches pull requests and drops the ones it left out; issues find the PRs that close them", () => {
  const store = loadStore(snapshot([pullRequest(1, { closing_issue_ids: ["I_7"] }), pullRequest(2)]));
  assert.equal(prByKey(store, "kuxyy/pard#1")?.node_id, "PR_1");
  const after = applyFetched(store, "PullRequests", ["PR_1", "PR_2"], snapshot([
    pullRequest(2, { closing_issue_ids: ["I_7"] }),
  ]));
  assert.equal(after.pullRequests.has("PR_1"), false);
  assert.deepEqual(pullRequestsOfIssue(after, "I_7").map((p) => p.number), [2]);
  const both = loadStore(
    snapshot([
      pullRequest(9, { closing_issue_ids: ["I_7"], state: "merged", group: null }),
      pullRequest(3, { closing_issue_ids: ["I_7", "I_8"] }),
    ]),
  );
  assert.deepEqual(pullRequestsOfIssue(both, "I_7").map((p) => p.number), [3, 9], "open first");
  assert.deepEqual(pullRequestsOfIssue(both, "I_8").map((p) => p.number), [3]);
});

test("unknown merge eligibility is never shown as ready to merge", () => {
  const unknown = pullRequest(1, { review_decision: "approved", merge_eligibility: "unknown", group: "Approved" });
  const ready = pullRequest(2, { review_decision: "approved", merge_eligibility: "mergeable", group: "ReadyToMerge" });
  const groups = groupPullRequests([unknown, ready], NO_PR_FILTERS, "kuxyy", []);
  assert.deepEqual(
    groups.map((g) => [g.group, g.prs.map((p) => p.number)]),
    [
      ["Approved", [1]],
      ["ReadyToMerge", [2]],
    ],
  );
  // The list never regroups on its own: an unknown PR the engine left ungrouped stays out of Ready.
  const waiting = pullRequest(3, { merge_eligibility: "unknown", check_rollup: "success" });
  assert.equal(groupPullRequests([waiting], NO_PR_FILTERS, "kuxyy", [])[0]?.group, "WaitingForReview");
});
