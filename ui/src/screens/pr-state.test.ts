import { test } from "node:test";
import assert from "node:assert/strict";
import type { PrGroupView } from "../ipc/bindings.ts";
import { ATTENTION_ORDER, PR_STATE, summarizePrState } from "./pr-state.ts";
import type { LinkedPr } from "./issue-list.ts";
import { GROUP_ORDER, GROUP_TITLES } from "./pr-list.ts";

const GROUPS: readonly PrGroupView[] = [
  "ReadyToMerge",
  "ChecksFailed",
  "ChangesRequested",
  "Conflicts",
  "NeedsReview",
  "Blocked",
  "ChecksRunning",
  "Checking",
  "Draft",
];

function pr(number: number, group: PrGroupView | null, extra: Partial<LinkedPr> = {}): LinkedPr {
  return { key: `kuxyy/pard#${number}`, number, title: `PR ${number}`, state: "open", group, ...extra };
}

test("every group has a label, an icon and a tone, and the label is the page's title", () => {
  for (const group of GROUPS) {
    const view = PR_STATE[group];
    assert.equal(view.label, GROUP_TITLES[group], group);
    assert.ok(view.icon.length > 0, group);
  }
  assert.deepEqual(Object.keys(PR_STATE).sort(), [...GROUPS].sort());
});

test("the icons and tones are the ones the owner approved", () => {
  const drawn = Object.fromEntries(GROUPS.map((g) => [g, `${PR_STATE[g].icon}/${PR_STATE[g].tone}`]));
  assert.deepEqual(drawn, {
    Draft: "draft/muted",
    ChecksFailed: "check/failure",
    ChecksRunning: "check/running",
    Checking: "check/queued",
    ReadyToMerge: "check/success",
    NeedsReview: "eye/queued",
    ChangesRequested: "comment-plus/failure",
    Conflicts: "alert/failure",
    Blocked: "ban/queued",
  });
});

test("the attention order lists every group once, and the page order lists every open one", () => {
  assert.deepEqual(ATTENTION_ORDER, [
    "ChecksFailed",
    "ChangesRequested",
    "Conflicts",
    "NeedsReview",
    "Blocked",
    "ChecksRunning",
    "Checking",
    "ReadyToMerge",
    "Draft",
  ]);
  assert.deepEqual([...ATTENTION_ORDER].sort(), [...GROUPS].sort());
  assert.deepEqual(
    GROUP_ORDER.filter((g) => g !== "Merged" && g !== "Closed").sort(),
    [...GROUPS].sort(),
  );
});

test("one open pull request shows its own state and no +N", () => {
  const s = summarizePrState([pr(12, "ChecksRunning")]);
  assert.equal(s?.lead.key, "kuxyy/pard#12");
  assert.equal(s?.view.label, "Checks running");
  assert.equal(s?.more, 0);
  assert.equal(s?.description, "Pull request state: Checks running");
});

test("with several, the one that needs attention most wins and the rest count as +N", () => {
  const s = summarizePrState([pr(1, "ReadyToMerge"), pr(2, "Draft"), pr(3, "NeedsReview"), pr(4, "ChecksFailed")]);
  assert.equal(s?.lead.number, 4);
  assert.equal(s?.more, 3);
  assert.equal(summarizePrState([pr(1, "Draft"), pr(2, "ReadyToMerge")])?.lead.number, 2);
  assert.equal(summarizePrState([pr(1, "Blocked"), pr(2, "ChecksRunning")])?.lead.number, 1);
  assert.equal(summarizePrState([pr(5, "Checking"), pr(6, "ReadyToMerge")])?.lead.number, 5);
});

test("the same state on two pull requests keeps the lower number", () => {
  assert.equal(summarizePrState([pr(9, "Conflicts"), pr(3, "Conflicts")])?.lead.number, 3);
});

test("the tooltip lists each pull request as number, title and state", () => {
  const s = summarizePrState([pr(12, "ChecksFailed", { title: "Fix the loop" }), pr(13, "Draft")]);
  assert.deepEqual(s?.lines, ["#12 Fix the loop: Checks failed", "#13 PR 13: Draft"]);
  assert.equal(s?.description, "Pull request state: Checks failed, 1 more pull request");
});

test("only open pull requests count: merged and closed ones give no chip", () => {
  assert.equal(summarizePrState([]), null);
  assert.equal(summarizePrState([pr(1, null, { state: "merged" }), pr(2, null, { state: "closed" })]), null);
  const s = summarizePrState([pr(1, null, { state: "merged" }), pr(2, "Draft")]);
  assert.equal(s?.lead.number, 2);
  assert.equal(s?.more, 0);
});

test("a pull request that failed its checks opens on them", () => {
  assert.equal(summarizePrState([pr(1, "ChecksFailed")])?.opensOnChecks, true);
  assert.equal(summarizePrState([pr(1, "Conflicts")])?.opensOnChecks, false);
});
