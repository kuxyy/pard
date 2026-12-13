import { expect, test, type Page } from "@playwright/test";
import { answer, calls, emit, issueView, mockIpc } from "./tauri-mock.ts";

// The PR list and detail (milestone 7): filter and open by keyboard, the failed step from a
// linked issue, a refused review that opens again with its text, and the focus after a merge.

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };
const AGENT = { login: "octo-agent[bot]", avatar_url: "", is_bot: true };
const ME = { login: "kuxyy", avatar_url: "", is_bot: false };
const SOMEONE = { login: "alex", avatar_url: "", is_bot: false };

/** Pull request `number` of kuxyy/pard as `snapshot` and `fetch` return it. */
function prView(number: number, extra: Record<string, unknown> = {}) {
  return {
    node_id: `PR_${number}`,
    repo: "kuxyy/pard",
    repo_id: "R_pard",
    number,
    title: `PR ${number}`,
    author: AGENT,
    labels: [] as { name: string; color: string }[],
    state: "open",
    is_draft: false,
    head_oid: `sha${number}0000000`,
    head_ref_name: `agent/pr-${number}`,
    head_ref_id: `REF_${number}`,
    head_repo: "kuxyy/pard",
    head_repo_id: "R_pard",
    base_ref_name: "main",
    is_head_default_branch: false,
    head_branch_deleted: false,
    default_merge_method: "Squash",
    review_decision: "review_required",
    requested_reviewers: [],
    check_rollup: "success",
    merge_eligibility: "mergeable",
    group: "WaitingForReview",
    closing_issue_ids: [] as string[],
    url: `https://github.com/kuxyy/pard/pull/${number}`,
    created_at: "2026-12-12T10:00:00Z",
    updated_at: `2026-12-12T11:${String(number).padStart(2, "0")}:00Z`,
    merged_at: null,
    closed_at: null,
    write: null,
    ...extra,
  };
}

/** The failed Actions check of a head, with its failed step named. */
function failedCheck(head: string) {
  return {
    repo: "kuxyy/pard",
    head_oid: head,
    context_key: "check_run:555",
    kind: "check_run",
    name: "CI / test",
    status: "completed",
    conclusion: "failure",
    details_url: "https://github.com/kuxyy/pard/actions/runs/20123456789/job/57000000001",
    provider: "GitHub Actions",
    actions_job: { repo: "kuxyy/pard", run_id: "20123456789", job_id: "57000000001", check_suite_id: "48000000002" },
    step_info: { kind: "Available", failed_steps: [{ name: "Run cargo test", number: 4, conclusion: "failure" }] },
    retry_capability: { kind: "ActionsRun", run_id: "20123456789" },
    updated_at: "2026-12-12T11:30:00Z",
  };
}

function detailView(pr: ReturnType<typeof prView>, extra: Record<string, unknown> = {}) {
  return {
    summary: pr,
    body: "Adds the thing.",
    reviews: [],
    comments: [],
    timeline: [],
    files: [{ path: "src/lib.rs", additions: 12, deletions: 3, status: "modified" }],
    checks: [],
    load_states: {},
    ...extra,
  };
}

function signedIn(page: Page, snapshot: Record<string, unknown>, extra: Record<string, unknown> = {}) {
  return mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"], projects: [] },
    available_sources: { repos: [], projects: [] },
    set_sources: null,
    sign_out: null,
    snapshot: { issues: [], project_items: [], projects: [], comments: [], ...snapshot },
    fetch: { issues: [], project_items: [], projects: [], comments: [], pull_requests: [] },
    ...extra,
  });
}

/** The modifier chip: Ctrl, or the command key on macOS. */
const MOD = /^(Ctrl|⌘)$/;

const prList = (page: Page) => page.getByRole("listbox", { name: "Pull requests" });
const focusedRow = (page: Page) => prList(page).locator('[role="option"][aria-selected="true"]');
const prDetail = (page: Page, n: number) => page.getByRole("region", { name: `Pull request kuxyy/pard#${n}` });

async function goToPrs(page: Page) {
  await page.goto("/");
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeVisible();
  await page.keyboard.press("g");
  await page.keyboard.press("p");
  await expect(prList(page)).toBeFocused();
}

test("G P lists PRs by group, filters by keyboard and opens and closes one with Enter and Esc", async ({ page }) => {
  await signedIn(page, {
    issues: [issueView(1)],
    pull_requests: [
      prView(1, { author: ME, is_draft: true, group: "Draft", title: "Draft the inbox" }),
      prView(2, { title: "Fix the sync loop" }),
      prView(3, { author: SOMEONE, check_rollup: "failure", group: "FailingChecks", title: "Tune the budget" }),
      prView(4, { state: "merged", group: null, title: "Merged before" }),
    ],
  });
  await goToPrs(page);
  await expect(prList(page).getByRole("group")).toHaveText([/Draft\s*1/, /Waiting for review\s*1/, /Failing checks\s*1/]);
  await expect(prList(page).getByRole("option")).toHaveCount(3);
  await expect(focusedRow(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
  await page.keyboard.press("j");
  await expect(focusedRow(page)).toHaveAttribute("data-key", "kuxyy/pard#2");

  // `/` filters; Enter gives the keys back to the rows.
  await page.keyboard.press("/");
  await expect(page.getByRole("searchbox", { name: "Filter pull requests" })).toBeFocused();
  await page.keyboard.type("budget");
  await page.keyboard.press("Enter");
  await expect(prList(page)).toBeFocused();
  await expect(prList(page).getByRole("option")).toHaveCount(1);
  await expect(focusedRow(page)).toHaveAttribute("data-key", "kuxyy/pard#3");

  await page.keyboard.press("Enter");
  await expect(prDetail(page, 3)).toBeVisible();
  await expect(prDetail(page, 3).locator(".detail-main")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(prDetail(page, 3)).toHaveCount(0);
  await expect(prList(page)).toBeFocused();
  await expect(focusedRow(page)).toHaveAttribute("data-key", "kuxyy/pard#3");

  // The author filter: an agent's PR (a bot account) under "Agents".
  await page.getByRole("searchbox", { name: "Filter pull requests" }).fill("");
  await page.getByRole("radio", { name: "Agents" }).click();
  await expect(prList(page).getByRole("option")).toHaveText([/#2/]);
  const visible = (await calls(page, "set_visible_prs")).at(-1)?.args as { prIds: string[] };
  expect(visible.prIds).toEqual(["PR_2"]);
});

test("a failed step shows from the linked issue, for the PR's current head", async ({ page }) => {
  const pr = prView(7, { closing_issue_ids: ["I_1"], check_rollup: "failure", group: "FailingChecks" });
  await signedIn(page, { issues: [issueView(1, "Fix the sync loop")], pull_requests: [pr] }, {
    pr_checks: [failedCheck(pr.head_oid)],
  });
  await page.goto("/");
  await expect(page.getByRole("listbox", { name: "Issues" }).locator('[aria-selected="true"]')).toHaveAttribute(
    "data-key",
    "kuxyy/pard#1",
  );
  await page.keyboard.press("Enter");
  const linked = page.getByRole("group", { name: "Pull requests" });
  await expect(linked).toContainText("PR 7");
  await linked.getByRole("button", { name: "Show checks of kuxyy/pard#7" }).click();
  const checks = page.getByRole("list", { name: "Checks of kuxyy/pard#7" });
  await expect(checks).toContainText("CI / test");
  await expect(checks.locator(".check-step")).toHaveText("Run cargo test");
  const asked = (await calls(page, "pr_checks")).at(-1)?.args as { repo: string; headOid: string };
  expect(asked).toEqual({ repo: "kuxyy/pard", headOid: pr.head_oid });

  // Opening the PR from the issue goes to its detail.
  await linked.getByRole("button", { name: "Open kuxyy/pard#7 PR 7" }).click();
  await expect(prDetail(page, 7)).toBeVisible();

  // The PR names the issue it closes by number and title, never by GitHub's node id.
  const closes = prDetail(page, 7).locator(".pr-closes");
  await expect(closes).toHaveText(/Closes\s*#1\s*Fix the sync loop/);
  await expect(closes).not.toContainText("I_1");
  await expect(closes.getByRole("button", { name: "Open kuxyy/pard#1 Fix the sync loop" })).toBeVisible();
});

test("the comment and review boxes show their keys in chips beside the text, not in the placeholder", async ({ page }) => {
  const pr = prView(6);
  await signedIn(page, { pull_requests: [pr] }, { pr_detail: detailView(pr) });
  await goToPrs(page);
  await page.keyboard.press("Enter");
  await expect(prDetail(page, 6)).toBeVisible();

  await page.keyboard.press("r");
  const comment = page.getByRole("textbox", { name: "Comment" });
  await expect(comment).toBeFocused();
  await expect(comment).not.toHaveAttribute("placeholder", /Enter/);
  const commentKeys = prDetail(page, 6).locator(".comment-compose-foot .comment-keys");
  await expect(commentKeys).toBeVisible();
  await expect(commentKeys.locator("kbd.key")).toHaveText([MOD, "Enter", "Esc"]);
  // The keys stay once there is text, and the button sends what the keys send.
  const send = prDetail(page, 6).getByRole("button", { name: "Comment", exact: true });
  await expect(send).toBeDisabled();
  await comment.fill("Looks right");
  await expect(commentKeys).toBeVisible();
  await send.click();
  const posted = (await calls(page, "post_pr_comment")).at(-1)?.args as Record<string, string>;
  expect(posted).toMatchObject({ prId: "PR_6", body: "Looks right" });

  await prDetail(page, 6).locator(".detail-main").focus();
  await page.keyboard.press("v");
  const review = page.getByRole("textbox", { name: "Review text" });
  await expect(review).toBeFocused();
  await expect(review).not.toHaveAttribute("placeholder", /Enter/);
  const reviewKeys = page.getByRole("group", { name: "Review" }).locator(".comment-keys");
  await expect(reviewKeys).toContainText("approve");
  await expect(reviewKeys).toContainText("request changes");
  await expect(reviewKeys.locator("kbd.key")).toHaveText([MOD, "Enter", MOD, "Shift", "Enter", "Esc"]);
});

test("at the narrowest window the author filter shows all four choices beside the menus", async ({ page }) => {
  await page.setViewportSize({ width: 720, height: 480 });
  await signedIn(page, { pull_requests: [prView(1)] });
  await goToPrs(page);
  const others = await page.getByRole("radio", { name: "Others" }).boundingBox();
  const repo = await page.getByRole("combobox", { name: "Repository" }).boundingBox();
  const group = await page.getByRole("radiogroup", { name: "Author" }).boundingBox();
  expect(others).not.toBeNull();
  expect(repo).not.toBeNull();
  expect(group).not.toBeNull();
  if (others === null || repo === null || group === null) return;
  // Inside its own frame, and clear of the repository menu.
  expect(others.x + others.width).toBeLessThanOrEqual(group.x + group.width);
  expect(group.x + group.width).toBeLessThanOrEqual(repo.x);
});

test("a review GitHub refused opens again with its text", async ({ page }) => {
  const pr = prView(5);
  await signedIn(page, { pull_requests: [pr] }, { pr_detail: detailView(pr) });
  await goToPrs(page);
  await page.keyboard.press("Enter");
  await expect(prDetail(page, 5)).toBeVisible();

  // Request changes needs text: nothing is sent without it.
  await page.keyboard.press("v");
  const text = page.getByRole("textbox", { name: "Review text" });
  await expect(text).toBeFocused();
  await page.getByRole("button", { name: "Request changes" }).click();
  await expect(prDetail(page, 5).getByRole("alert")).toHaveText("Say what to change.");
  expect(await calls(page, "submit_pr_review")).toHaveLength(0);

  await text.fill("Split the reader in two");
  await page.getByRole("button", { name: "Request changes" }).click();
  await expect(text).toHaveCount(0);
  const sent = (await calls(page, "submit_pr_review")).at(-1)?.args as Record<string, string>;
  expect(sent).toMatchObject({ prId: "PR_5", headOid: pr.head_oid, event: "RequestChanges", body: "Split the reader in two" });

  // The queue tried it and GitHub refused: the review shows the reason and its text comes back.
  await answer(page, "pr_review_draft", "Split the reader in two");
  await answer(page, "pr_detail", detailView(pr, {
    reviews: [
      {
        node_id: sent.localId,
        pr_id: "PR_5",
        author: ME,
        state: "changes_requested",
        body: "Split the reader in two",
        commit_oid: pr.head_oid,
        submitted_at: "2026-12-12T11:40:00Z",
        write: { state: "Rejected", reason: "Review cannot be submitted by this user" },
      },
    ],
  }));
  await answer(page, "fetch", { issues: [], project_items: [], projects: [], comments: [], pull_requests: [pr] });
  await emit(page, "changed", { entity: "PullRequests", ids: ["PR_5"] });
  await expect(prDetail(page, 5).getByRole("alert")).toContainText("Review cannot be submitted by this user");
  await page.getByRole("button", { name: "Edit the refused review" }).click();
  await expect(page.getByRole("textbox", { name: "Review text" })).toHaveValue("Split the reader in two");
  await expect(page.getByRole("textbox", { name: "Review text" })).toBeFocused();
});

test("M merges after a question, then the branch delete has the focus and the list moves on", async ({ page }) => {
  const ready = prView(9, { review_decision: "approved", group: "ReadyToMerge", title: "Ship it" });
  const next = prView(8, { review_decision: "approved", group: "ReadyToMerge", title: "Next one" });
  await signedIn(page, { pull_requests: [ready, next] }, { pr_detail: detailView(ready) });
  await goToPrs(page);
  await expect(focusedRow(page)).toHaveAttribute("data-key", "kuxyy/pard#9");
  await page.keyboard.press("Enter");
  await expect(prDetail(page, 9)).toBeVisible();

  await page.keyboard.press("m");
  const confirm = page.getByRole("alertdialog", { name: "Merge" });
  await expect(confirm).toContainText(`Squash and merge kuxyy/pard#9 at ${ready.head_oid.slice(0, 7)}?`);
  await expect(confirm.getByRole("button", { name: "Merge" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(confirm).toHaveCount(0);
  const merged = (await calls(page, "merge_pr")).at(-1)?.args;
  expect(merged).toEqual({ prId: "PR_9", expectedHeadOid: ready.head_oid, method: "Squash" });
  // Queued, not confirmed: still open until the engine says it merged.
  await expect(prDetail(page, 9).locator(".state-badge")).toHaveText("Open");

  await answer(page, "fetch", {
    issues: [],
    project_items: [],
    projects: [],
    comments: [],
    pull_requests: [{ ...ready, state: "merged", group: null, merged_at: "2026-12-12T12:00:00Z" }],
  });
  await emit(page, "changed", { entity: "PullRequests", ids: ["PR_9"] });
  await expect(prDetail(page, 9).locator(".state-badge")).toHaveText("Merged");
  const del = page.getByRole("button", { name: "Delete branch agent/pr-9" });
  await expect(del).toBeFocused();
  await page.keyboard.press("Enter");
  const deleted = (await calls(page, "delete_pr_branch")).at(-1)?.args;
  expect(deleted).toEqual({
    prId: "PR_9",
    headRepo: "kuxyy/pard",
    headRefId: "REF_9",
    headRefName: "agent/pr-9",
    expectedHeadOid: ready.head_oid,
  });

  // Back to the list: the merged PR left its group and the focus is on the one that took its place.
  await page.keyboard.press("Escape");
  await expect(prList(page)).toBeFocused();
  await expect(prList(page).getByRole("option")).toHaveCount(1);
  await expect(focusedRow(page)).toHaveAttribute("data-key", "kuxyy/pard#8");
});

test("D makes a draft ready and back; back in the list the focus stays on that PR in its new group", async ({ page }) => {
  const draft = (n: number, title: string) => prView(n, { title, author: ME, is_draft: true, group: "Draft" });
  await signedIn(page, {
    issues: [issueView(1)],
    pull_requests: [draft(3, "Tune the budget"), draft(2, "Fix the sync loop")],
  }, { set_pr_draft: true });
  await goToPrs(page);
  await expect(prList(page).getByRole("group")).toHaveText([/Draft\s*2/]);
  // The first row, opened without moving: the focus is only where the list starts.
  await expect(focusedRow(page)).toHaveAttribute("data-key", "kuxyy/pard#3");
  await page.keyboard.press("Enter");
  await expect(prDetail(page, 3).locator(".detail-main")).toBeFocused();

  await page.keyboard.press("d");
  await expect.poll(async () => (await calls(page, "set_pr_draft")).map((c) => c.args)).toEqual([
    { prId: "PR_3", isDraft: false },
  ]);
  const ready = prView(3, { title: "Tune the budget", author: ME, is_draft: false, group: "WaitingForReview" });
  await answer(page, "fetch", { issues: [], project_items: [], projects: [], comments: [], pull_requests: [ready] });
  await emit(page, "changed", { entity: "PullRequests", ids: ["PR_3"] });
  await expect(prDetail(page, 3).getByRole("button", { name: /Convert to draft/ })).toBeVisible();

  await page.keyboard.press("Escape");
  await expect(prList(page)).toBeFocused();
  await expect(prList(page).getByRole("group")).toHaveText([/Draft\s*1/, /Waiting for review\s*1/]);
  await expect(focusedRow(page)).toHaveAttribute("data-key", "kuxyy/pard#3");

  await page.keyboard.press("Enter");
  await page.keyboard.press("d");
  await expect.poll(async () => (await calls(page, "set_pr_draft")).map((c) => c.args)[1]).toEqual({
    prId: "PR_3",
    isDraft: true,
  });
});
