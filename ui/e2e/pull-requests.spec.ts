import { expect, test, type Page } from "@playwright/test";
import { answer, calls, emit, failure, issueView, mockIpc, PENDING, tokenRgb } from "./tauri-mock.ts";
import { recordedExits, recordMotion, settled } from "./motion.ts";
import { pickOption } from "./select.ts";

// The PR list and detail (milestone 7), side by side: filter and open by keyboard, collapsible
// groups, the Overview and Files tabs, the failed step from a linked issue, a refused review that
// opens again with its text, and the focus after a merge.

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
    group: "NeedsReview",
    closing_issue_ids: [] as string[],
    url: `https://github.com/kuxyy/pard/pull/${number}`,
    created_at: "2026-12-12T10:00:00Z",
    updated_at: `2026-12-12T11:${String(number).padStart(2, "0")}:00Z`,
    merged_at: null,
    closed_at: null,
    body: "",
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

function detailView(pr: Record<string, unknown>, extra: Record<string, unknown> = {}) {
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
    sources: { repos: ["kuxyy/pard"] },
    available_sources: { repos: [] },
    set_sources: null,
    sign_out: null,
    snapshot: { issues: [], comments: [], ...snapshot },
    fetch: { issues: [], comments: [], pull_requests: [] },
    ...extra,
  });
}

/** A screenshot for a person to look at, in the test's output folder. */
async function shot(page: Page, name: string) {
  await page.screenshot({ path: test.info().outputPath(`${name}.png`) });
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

test("G P lists PRs by group, filters by keyboard and opens and leaves one with Enter and Esc", async ({ page }) => {
  await signedIn(page, {
    issues: [issueView(1)],
    pull_requests: [
      prView(1, { author: ME, is_draft: true, group: "Draft", title: "Draft the inbox" }),
      prView(2, { title: "Fix the sync loop" }),
      prView(3, { author: SOMEONE, check_rollup: "failure", group: "ChecksFailed", title: "Tune the budget" }),
      prView(4, { state: "merged", group: null, title: "Merged before" }),
    ],
  });
  await goToPrs(page);
  await expect(prList(page).getByRole("group")).toHaveText([
    /Checks failed\s*1/,
    /Needs review\s*1/,
    /Draft\s*1/,
    /Merged\s*1/,
  ]);
  // The merged PR waits in its collapsed group: only the open ones are rows.
  await expect(prList(page).getByRole("option")).toHaveCount(3);
  await expect(focusedRow(page)).toHaveAttribute("data-key", "kuxyy/pard#3");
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
  await expect(prList(page)).toBeFocused();
  await expect(focusedRow(page)).toHaveAttribute("data-key", "kuxyy/pard#3");
  // The list has the keys again; the right pane keeps showing the focused row.
  await expect(prDetail(page, 3)).toBeVisible();

  // The author filter: an agent's PR (a bot account) under "Agents".
  await page.getByRole("searchbox", { name: "Filter pull requests" }).fill("");
  await page.getByRole("radio", { name: "Agents" }).click();
  await expect(prList(page).getByRole("option")).toHaveCount(1);
  await expect(prList(page).getByRole("option")).toHaveAttribute("data-key", "kuxyy/pard#2");
  const visible = (await calls(page, "set_visible_prs")).at(-1)?.args as { prIds: string[] };
  expect(visible.prIds).toEqual(["PR_2"]);
});

test("a failed step shows from the linked issue, for the PR's current head", async ({ page }) => {
  const pr = prView(7, { closing_issue_ids: ["I_1"], check_rollup: "failure", group: "ChecksFailed" });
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
  const closes = prDetail(page, 7).getByRole("group", { name: "Resolves" });
  await expect(closes).toHaveText(/Resolves\s*#1\s*Fix the sync loop/);
  await expect(closes).not.toContainText("I_1");
  await expect(closes.getByRole("button", { name: "Open kuxyy/pard#1 Fix the sync loop" })).toBeVisible();
});

test("the open pull request sits on the card's background, with no box of its own", async ({ page }) => {
  const pr = prView(6);
  await signedIn(page, { pull_requests: [pr] }, { pr_detail: detailView(pr) });
  await goToPrs(page);
  await page.keyboard.press("Enter");
  await expect(prDetail(page, 6)).toBeVisible();
  await expect(page.locator(".pr-detail")).toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
  await shot(page, "pr-detail-on-the-card");
});

test("the comment and review boxes show their keys in the footer while focused, not in the placeholder", async ({ page }) => {
  const pr = prView(6);
  await signedIn(page, { pull_requests: [pr] }, { pr_detail: detailView(pr) });
  await goToPrs(page);
  await page.keyboard.press("Enter");
  await expect(prDetail(page, 6)).toBeVisible();

  await page.keyboard.press("r");
  const comment = page.getByRole("textbox", { name: "Comment" });
  await expect(comment).toBeFocused();
  await expect(comment).not.toHaveAttribute("placeholder", /Enter/);
  const hints = page.locator(".hint-bar");
  await expect(hints.locator("kbd.key")).toHaveText([MOD, "Enter", "Esc"]);
  // The keys stay once there is text, and the button sends what the keys send.
  const send = prDetail(page, 6).getByRole("button", { name: "Comment", exact: true });
  await expect(send).toBeDisabled();
  await comment.fill("Looks right");
  await expect(hints.locator("kbd.key")).toHaveText([MOD, "Enter", "Esc"]);
  await send.click();
  const posted = (await calls(page, "post_pr_comment")).at(-1)?.args as Record<string, string>;
  expect(posted).toMatchObject({ prId: "PR_6", body: "Looks right" });

  await prDetail(page, 6).locator(".detail-main").focus();
  await page.keyboard.press("v");
  const review = page.getByRole("textbox", { name: "Review text" });
  await expect(review).toBeFocused();
  await expect(review).not.toHaveAttribute("placeholder", /Enter/);
  await expect(hints).toContainText("approve");
  await expect(hints).toContainText("request changes");
  await expect(hints.locator("kbd.key")).toHaveText([MOD, "Enter", MOD, "Shift", "Enter", "Esc"]);
  // Out of the box, the footer goes back to the pull request's keys.
  await page.keyboard.press("Escape");
  await prDetail(page, 6).locator(".detail-main").focus();
  await expect(hints.locator(".hint")).toHaveText(["R comment", "E edit", "V review", "M merge", "Esc back"]);
});

test("at the narrowest window one pane shows, and the filter bar keeps all four authors in its width", async ({ page }) => {
  await page.setViewportSize({ width: 720, height: 480 });
  const pr = prView(1);
  await signedIn(page, { pull_requests: [pr] }, { pr_detail: detailView(pr) });
  await goToPrs(page);
  // Too narrow for two panes: the list alone, then the open PR alone.
  await expect(prDetail(page, 1)).toBeHidden();
  const others = await page.getByRole("radio", { name: "Others" }).boundingBox();
  const group = await page.getByRole("radiogroup", { name: "Author" }).boundingBox();
  const bar = page.locator(".pr-filters");
  expect(others).not.toBeNull();
  expect(group).not.toBeNull();
  if (others === null || group === null) return;
  // Inside its own frame, and the bar does not overflow.
  expect(others.x + others.width).toBeLessThanOrEqual(group.x + group.width);
  expect(await bar.evaluate((node) => node.scrollWidth <= node.clientWidth)).toBe(true);
  await expect(page.getByRole("button", { name: "Filter", exact: true })).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(prDetail(page, 1)).toBeVisible();
  await expect(prList(page)).toBeHidden();
  await page.keyboard.press("Escape");
  await expect(prList(page)).toBeFocused();
  await expect(prDetail(page, 1)).toBeHidden();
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
  await answer(page, "fetch", { issues: [], comments: [], pull_requests: [pr] });
  await emit(page, "changed", { entity: "PullRequests", ids: ["PR_5"] });
  await expect(prDetail(page, 5).getByRole("alert")).toContainText("Review cannot be submitted by this user");
  await page.getByRole("button", { name: "Edit the refused review" }).click();
  // The review is typed in the Markdown editor, like every comment.
  await expect(page.getByRole("textbox", { name: "Review text" })).toHaveClass(/cm-content/);
  await expect(page.getByRole("textbox", { name: "Review text" })).toHaveText("Split the reader in two", { useInnerText: true });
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
  await expect(prDetail(page, 9).locator(".pr-state-badge")).toHaveText("Open");

  await answer(page, "fetch", {
    issues: [],
    comments: [],
    pull_requests: [{ ...ready, state: "merged", group: null, merged_at: "2026-12-12T12:00:00Z" }],
  });
  await emit(page, "changed", { entity: "PullRequests", ids: ["PR_9"] });
  await expect(prDetail(page, 9).locator(".pr-state-badge")).toHaveText("Merged");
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
  const ready = prView(3, { title: "Tune the budget", author: ME, is_draft: false, group: "NeedsReview" });
  await answer(page, "fetch", { issues: [], comments: [], pull_requests: [ready] });
  await emit(page, "changed", { entity: "PullRequests", ids: ["PR_3"] });
  await expect(prDetail(page, 3).getByRole("button", { name: /Convert to draft/ })).toBeVisible();

  await page.keyboard.press("Escape");
  await expect(prList(page)).toBeFocused();
  await expect(prList(page).getByRole("group")).toHaveText([/Needs review\s*1/, /Draft\s*1/]);
  await expect(focusedRow(page)).toHaveAttribute("data-key", "kuxyy/pard#3");

  await page.keyboard.press("Enter");
  await page.keyboard.press("d");
  await expect.poll(async () => (await calls(page, "set_pr_draft")).map((c) => c.args)[1]).toEqual({
    prId: "PR_3",
    isDraft: true,
  });
});

/** The PR list's `fetch` answer, with these PRs. */
const prFetch = (...prs: Record<string, unknown>[]) => ({
  issues: [],
  comments: [],
  pull_requests: prs,
});

async function openPr(page: Page, n: number) {
  await goToPrs(page);
  await page.keyboard.press("Enter");
  await expect(prDetail(page, n)).toBeVisible();
}

test("a comment GitHub refused comes back into the box to edit, and is never sent twice", async ({ page }) => {
  const pr = prView(11);
  await signedIn(page, { pull_requests: [pr] }, { fetch: prFetch(pr), pr_detail: detailView(pr) });
  await openPr(page, 11);

  await page.keyboard.press("r");
  await page.getByRole("textbox", { name: "Comment" }).fill("Ship it after the rename");
  await page.keyboard.press("Control+Enter");
  await expect(page.getByRole("textbox", { name: "Comment" })).toHaveCount(0);
  const posted = (await calls(page, "post_pr_comment")).map((c) => c.args as Record<string, string>);
  expect(posted).toHaveLength(1);
  const localId = posted[0]?.localId ?? "";
  expect(posted[0]).toMatchObject({ prId: "PR_11", body: "Ship it after the rename" });

  // Queued: the detail shows it under its local id.
  const queued = {
    node_id: localId,
    pr_id: "PR_11",
    repo: "kuxyy/pard",
    pr_number: 11,
    author_login: "kuxyy",
    author_avatar_url: "",
    body: "Ship it after the rename",
    created_at: "2026-12-12T11:50:00Z",
    updated_at: "2026-12-12T11:50:00Z",
    write: { state: "Pending" },
  };
  await answer(page, "pr_detail", detailView(pr, { comments: [queued] }));
  await emit(page, "changed", { entity: "PullRequests", ids: ["PR_11"] });
  await expect(prDetail(page, 11).locator(".comment")).toHaveCount(1);

  // Refused: the comment leaves the list and its text is back in the box, saved as the draft.
  const refused = { ...pr, write: { state: "Rejected", reason: "Comment is too long" } };
  await answer(page, "pr_detail", detailView(refused, { comments: [] }));
  await answer(page, "fetch", prFetch(refused));
  await emit(page, "changed", { entity: "PullRequests", ids: ["PR_11"] });
  const box = page.getByRole("textbox", { name: "Comment" });
  await expect(box).toHaveText("Ship it after the rename", { useInnerText: true });
  await expect(prDetail(page, 11).getByRole("alert").first()).toContainText("Comment is too long");
  await expect(prDetail(page, 11).locator(".comment")).toHaveCount(0);
  await expect
    .poll(async () => (await calls(page, "set_pr_comment_draft")).map((c) => (c.args as { body: string }).body).at(-1))
    .toBe("Ship it after the rename");
  expect(await calls(page, "post_pr_comment")).toHaveLength(1);

  // The text can be edited and sent again, once.
  await box.fill("Ship it after the rename, shorter");
  await prDetail(page, 11).getByRole("button", { name: "Comment", exact: true }).click();
  const again = (await calls(page, "post_pr_comment")).map((c) => c.args as Record<string, string>);
  expect(again).toHaveLength(2);
  expect(again[1]).toMatchObject({ prId: "PR_11", body: "Ship it after the rename, shorter" });
  expect(again[1]?.localId).not.toBe(localId);
});

test("a comment the engine did not take stays in the box with the reason", async ({ page }) => {
  const pr = prView(12);
  await signedIn(page, { pull_requests: [pr] }, { fetch: prFetch(pr), pr_detail: detailView(pr), post_pr_comment: failure("The pull request is locked") });
  await openPr(page, 12);
  await page.keyboard.press("r");
  const box = page.getByRole("textbox", { name: "Comment" });
  await box.fill("Thanks");
  await page.keyboard.press("Control+Enter");
  await expect(prDetail(page, 12).getByRole("alert")).toContainText("The pull request is locked");
  await expect(box).toHaveText("Thanks", { useInnerText: true });
});

test("re-running a failed check asks for its run at the head shown; an external status cannot be re-run", async ({ page }) => {
  const pr = prView(13, { check_rollup: "failure", group: "ChecksFailed" });
  const external = {
    ...failedCheck(pr.head_oid),
    context_key: "status:vercel",
    kind: "status_context",
    name: "Vercel",
    provider: "Vercel",
    actions_job: null,
    step_info: { kind: "NotApplicableExternal" },
    retry_capability: { kind: "Unsupported" },
  };
  await signedIn(page, { pull_requests: [pr] }, { fetch: prFetch(pr), pr_detail: detailView(pr, { checks: [external] }) });
  await openPr(page, 13);
  const checks = prDetail(page, 13).getByRole("region", { name: "Checks" });
  await expect(checks).toContainText("Vercel");
  // Only an external status failed: nothing here can re-run it.
  await expect(checks.getByRole("button", { name: /Re-run/ })).toHaveCount(0);
  await page.keyboard.press("t");
  expect(await calls(page, "retry_failed_check")).toHaveLength(0);

  const failed = failedCheck(pr.head_oid);
  await answer(page, "pr_detail", detailView(pr, { checks: [failed, external] }));
  await emit(page, "changed", { entity: "PullRequests", ids: ["PR_13"] });
  const rerun = checks.getByRole("button", { name: /Re-run failed/ });
  await expect(rerun).toBeEnabled();
  await rerun.click();
  expect((await calls(page, "retry_failed_check")).map((c) => c.args)).toEqual([
    { prId: "PR_13", headOid: pr.head_oid, target: { kind: "ActionsRun", run_id: "20123456789" } },
  ]);
  await expect(checks.getByRole("button", { name: /Re-run requested/ })).toBeDisabled();

  // The same head, but the Reader saw the run fail again: the retry is offered again.
  await answer(page, "pr_detail", detailView(pr, { checks: [{ ...failed, updated_at: "2026-12-12T11:55:00Z" }, external] }));
  await emit(page, "changed", { entity: "PullRequests", ids: ["PR_13"] });
  await expect(checks.getByRole("button", { name: /Re-run failed/ })).toBeEnabled();
});

test("a merge GitHub refused shows the reason and leaves the PR open", async ({ page }) => {
  const pr = prView(14, { review_decision: "approved", group: "ReadyToMerge" });
  await signedIn(page, { pull_requests: [pr] }, { fetch: prFetch(pr), pr_detail: detailView(pr) });
  await openPr(page, 14);
  await page.keyboard.press("m");
  await page.getByRole("alertdialog", { name: "Merge" }).getByRole("button", { name: "Merge" }).click();
  expect((await calls(page, "merge_pr")).map((c) => c.args)).toEqual([
    { prId: "PR_14", expectedHeadOid: pr.head_oid, method: "Squash" },
  ]);

  const refused = { ...pr, write: { state: "Rejected", reason: "Head branch was modified" } };
  await answer(page, "fetch", prFetch(refused));
  await answer(page, "pr_detail", detailView(refused));
  await emit(page, "changed", { entity: "PullRequests", ids: ["PR_14"] });
  await expect(prDetail(page, 14).getByRole("alert")).toContainText("GitHub refused: Head branch was modified");
  await expect(prDetail(page, 14).locator(".pr-state-badge")).toHaveText("Open");
  await expect(prDetail(page, 14).getByRole("button", { name: /Squash and merge/ })).toBeEnabled();
  await expect(page.getByRole("button", { name: /Delete branch/ })).toHaveCount(0);
});

test("a branch delete GitHub refused shows the reason and the PR stays merged", async ({ page }) => {
  const pr = prView(15, { review_decision: "approved", group: "ReadyToMerge" });
  await signedIn(page, { pull_requests: [pr] }, { fetch: prFetch(pr), pr_detail: detailView(pr) });
  await openPr(page, 15);
  await page.keyboard.press("m");
  await page.keyboard.press("Enter");
  const merged = { ...pr, state: "merged", group: null, merged_at: "2026-12-12T12:00:00Z" };
  await answer(page, "fetch", prFetch(merged));
  await emit(page, "changed", { entity: "PullRequests", ids: ["PR_15"] });
  const del = page.getByRole("button", { name: "Delete branch agent/pr-15" });
  await expect(del).toBeFocused();
  await page.keyboard.press("Enter");
  expect((await calls(page, "delete_pr_branch")).map((c) => c.args)).toEqual([
    { prId: "PR_15", headRepo: "kuxyy/pard", headRefId: "REF_15", headRefName: "agent/pr-15", expectedHeadOid: pr.head_oid },
  ]);

  const refused = { ...merged, write: { state: "Rejected", reason: "Reference is protected" } };
  await answer(page, "fetch", prFetch(refused));
  await emit(page, "changed", { entity: "PullRequests", ids: ["PR_15"] });
  await expect(prDetail(page, 15).getByRole("alert")).toContainText("GitHub refused: Reference is protected");
  await expect(prDetail(page, 15).locator(".pr-state-badge")).toHaveText("Merged");
  await expect(page.getByRole("button", { name: "Delete branch agent/pr-15" })).toBeVisible();
  expect(await calls(page, "merge_pr")).toHaveLength(1);
});

test("a review whose draft could not be saved is not sent", async ({ page }) => {
  const pr = prView(16);
  await signedIn(page, { pull_requests: [pr] }, { fetch: prFetch(pr), pr_detail: detailView(pr), set_pr_review_draft: failure("disk is full") });
  await openPr(page, 16);
  await page.keyboard.press("v");
  await page.getByRole("textbox", { name: "Review text" }).fill("Fine by me");
  await page.getByRole("button", { name: "Approve" }).click();
  await expect(page.getByRole("group", { name: "Review" }).getByRole("alert")).toContainText(
    "Could not save the review draft, so it was not sent: disk is full",
  );
  expect(await calls(page, "submit_pr_review")).toHaveLength(0);
  await expect(page.getByRole("textbox", { name: "Review text" })).toHaveText("Fine by me", { useInnerText: true });
});

test("a review's draft is cleared only when GitHub takes that review, not an older one with its text", async ({ page }) => {
  const pr = prView(17);
  const older = {
    node_id: "PRR_old",
    pr_id: "PR_17",
    author: ME,
    state: "commented",
    body: "Looks good",
    commit_oid: pr.head_oid,
    submitted_at: "2026-12-12T09:00:00Z",
    write: null,
  };
  await signedIn(page, { pull_requests: [pr] }, { fetch: prFetch(pr), pr_detail: detailView(pr, { reviews: [older] }) });
  await openPr(page, 17);
  await page.keyboard.press("v");
  await page.getByRole("textbox", { name: "Review text" }).fill("Looks good");
  await page.getByRole("button", { name: "Approve" }).click();
  const sent = (await calls(page, "submit_pr_review")).at(-1)?.args as Record<string, string>;
  const cleared = async () => (await calls(page, "set_pr_review_draft")).filter((c) => (c.args as { body: string }).body === "");

  // The detail read again with only the older review: the draft stays.
  await answer(page, "pr_detail", detailView(pr, { reviews: [older] }));
  await emit(page, "changed", { entity: "PullRequests", ids: ["PR_17"] });
  await answer(page, "pr_detail", detailView(pr, {
    reviews: [older, { ...older, node_id: sent.localId, state: "approved", write: { state: "Pending" } }],
  }));
  await emit(page, "changed", { entity: "PullRequests", ids: ["PR_17"] });
  await expect(prDetail(page, 17).locator(".review-item")).toHaveCount(2);
  expect(await cleared()).toHaveLength(0);

  // GitHub took it: its own review replaced the local one, and only now the draft goes.
  await answer(page, "pr_detail", detailView(pr, {
    reviews: [older, { ...older, node_id: "PRR_new", state: "approved" }],
  }));
  await emit(page, "changed", { entity: "PullRequests", ids: ["PR_17"] });
  await expect.poll(async () => (await cleared()).length).toBe(1);
});

test("a detail that could not be read says so and reads again on request", async ({ page }) => {
  const pr = prView(18);
  await signedIn(page, { pull_requests: [pr] }, { fetch: prFetch(pr), pr_detail: failure("database is locked") });
  await openPr(page, 18);
  const description = prDetail(page, 18).getByLabel("Description");
  await expect(description.getByRole("alert")).toContainText("Could not read the pull request: database is locked");
  await answer(page, "pr_detail", detailView(pr));
  await description.getByRole("button", { name: "Try again" }).click();
  await expect(description).toContainText("Adds the thing.");
  await expect(description.getByRole("alert")).toHaveCount(0);
});

test("the filter bar runs over both panes, and the repository and label sit behind the filter icon", async ({ page }) => {
  const bug = prView(31, { title: "Fix the crash", labels: [{ name: "bug", color: "d73a4a" }] });
  const docs = prView(32, { title: "Write the docs", labels: [{ name: "docs", color: "0075ca" }] });
  await signedIn(page, { pull_requests: [bug, docs] }, { pr_detail: detailView(bug) });
  await goToPrs(page);
  const pane = page.getByRole("region", { name: /^Pull request kuxyy\/pard#3[12]$/ });
  await expect(pane).toBeVisible();
  const bar = await page.locator(".pr-filters").boundingBox();
  const list = await prList(page).boundingBox();
  const detail = await pane.boundingBox();
  if (bar === null || list === null || detail === null) throw new Error("not on screen");
  // From the list's left edge to the detail's right edge, above both.
  expect(Math.abs(bar.x - list.x)).toBeLessThan(2);
  expect(bar.x + bar.width).toBeGreaterThan(detail.x + detail.width - 2);
  expect(bar.y + bar.height).toBeLessThanOrEqual(Math.min(list.y, detail.y));
  await shot(page, "pr-filter-bar");

  await page.getByRole("button", { name: "Filter", exact: true }).click();
  await pickOption(page.getByRole("group", { name: "Filters" }).getByRole("combobox", { name: "Label" }), "docs");
  await page.keyboard.press("Escape");
  await expect(page.locator(".pr-filters .filter-chip")).toHaveText(["Label: docs"]);
  await expect(prList(page).getByRole("option")).toHaveCount(1);
  await page.getByRole("button", { name: "Remove filter Label: docs" }).click();
  await expect(prList(page).getByRole("option")).toHaveCount(2);
});

test("the list sits on the left and shows its first open PR on the right without taking the keys", async ({ page }) => {
  const ready = prView(21, { review_decision: "approved", group: "ReadyToMerge", title: "Ship the inbox" });
  const waiting = prView(22, { title: "Tune the budget" });
  await signedIn(page, { pull_requests: [ready, waiting] }, { pr_detail: detailView(ready) });
  await goToPrs(page);
  await expect(prDetail(page, 21)).toBeVisible();
  await expect(prList(page)).toBeFocused();
  const list = await prList(page).boundingBox();
  const detail = await prDetail(page, 21).boundingBox();
  expect(list).not.toBeNull();
  expect(detail).not.toBeNull();
  if (list === null || detail === null) return;
  expect(list.x + list.width).toBeLessThanOrEqual(detail.x);
  expect(list.width).toBeLessThanOrEqual(340);
  // The right pane follows J; nothing is open until Enter or a click.
  await page.keyboard.press("j");
  await expect(prDetail(page, 22)).toBeVisible();
  await expect(prList(page)).toBeFocused();
  await expect(page.locator(".hint-bar .hint")).not.toContainText(["M merge"]);
  await prList(page).getByRole("option", { name: "kuxyy/pard#21 Ship the inbox" }).click();
  await expect(prDetail(page, 21).locator(".detail-main")).toBeFocused();
  await shot(page, "pr-two-panes");
});

test("rows follow the list rules: 44 px, the selection stays tinted under the pointer, a neutral hover elsewhere", async ({ page }) => {
  const ready = prView(21, { review_decision: "approved", group: "ReadyToMerge", title: "Ship the inbox" });
  const waiting = prView(22, { title: "Tune the budget" });
  await signedIn(page, { pull_requests: [ready, waiting] }, { pr_detail: detailView(ready) });
  await goToPrs(page);
  const selected = prList(page).getByRole("option", { name: /Ship the inbox/ });
  const other = prList(page).getByRole("option", { name: /Tune the budget/ });
  await expect(selected).toHaveCSS("height", "44px");
  await expect(selected).toHaveCSS("border-radius", "8px");
  const tinted = await tokenRgb(page, "--bg-selected");
  await selected.hover();
  await expect(selected).toHaveCSS("background-color", tinted);
  await other.hover();
  await expect(other).toHaveCSS("background-color", await tokenRgb(page, "--bg-hover"));
  // With the pointer gone the selection dims back to its resting tint.
  await expect(selected).toHaveCSS("background-color", await tokenRgb(page, "--bg-selected-rest"));
});

test("open groups start expanded; Merged and Closed start collapsed and open on a click", async ({ page }) => {
  await signedIn(page, {
    pull_requests: [
      prView(31, { review_decision: "approved", group: "ReadyToMerge" }),
      prView(32),
      prView(33, { state: "merged", group: null, merged_at: "2026-12-12T12:00:00Z", title: "Merged one" }),
      prView(34, { state: "merged", group: null, merged_at: "2026-12-12T12:00:00Z" }),
      prView(35, { state: "closed", group: null, closed_at: "2026-12-12T12:00:00Z", title: "Closed one" }),
    ],
  });
  await goToPrs(page);
  const header = (name: RegExp) => prList(page).getByRole("button", { name });
  await expect(prList(page).getByRole("group")).toHaveText([
    /Ready to merge\s*1/,
    /Needs review\s*1/,
    /Merged\s*2/,
    /Closed\s*1/,
  ]);
  await expect(header(/^Ready to merge/)).toHaveAttribute("aria-expanded", "true");
  await expect(header(/^Needs review/)).toHaveAttribute("aria-expanded", "true");
  await expect(header(/^Merged/)).toHaveAttribute("aria-expanded", "false");
  await expect(header(/^Closed/)).toHaveAttribute("aria-expanded", "false");
  await expect(prList(page).getByRole("option")).toHaveCount(2);

  await header(/^Merged/).click();
  await expect(header(/^Merged/)).toHaveAttribute("aria-expanded", "true");
  await expect(prList(page).getByRole("group", { name: "Merged" }).getByRole("option")).toHaveCount(2);
  await header(/^Closed/).click();
  await expect(prList(page).getByRole("group", { name: "Closed" }).getByRole("option")).toHaveText([/Closed one/]);
  await expect(prList(page).getByRole("option")).toHaveCount(5);
  await header(/^Ready to merge/).click();
  await expect(header(/^Ready to merge/)).toHaveAttribute("aria-expanded", "false");
  await expect(prList(page).getByRole("option")).toHaveCount(4);
});

test("the Files tab lists the changed files with their lines, and Overview comes back", async ({ page }) => {
  const pr = prView(41);
  const files = [
    { path: "src/lib.rs", additions: 12, deletions: 3, status: "modified" },
    { path: "ui/src/App.tsx", additions: 244, deletions: 55, status: "modified" },
  ];
  await signedIn(page, { pull_requests: [pr] }, { pr_detail: detailView(pr, { body: "## What\n\n- **Adds** the thing", files }) });
  await openPr(page, 41);
  const detail = prDetail(page, 41);
  // The description is Markdown, and the bar adds up the lines.
  await expect(detail.getByLabel("Description").getByRole("heading", { name: "What" })).toBeVisible();
  await expect(detail.getByLabel("Description").locator("strong")).toHaveText("Adds");
  await expect(detail.locator(".pr-diffstat")).toHaveText("+256−58");
  const filesTab = detail.getByRole("tab", { name: /Files/ });
  await expect(filesTab).toHaveText("Files 2");
  await filesTab.click();
  await expect(filesTab).toHaveAttribute("aria-selected", "true");
  const list = detail.getByRole("region", { name: "Files" });
  await expect(list.locator(".pr-files-summary")).toHaveText(/2 files changed\s*\+256\s*−58/);
  await expect(list.locator(".file-item")).toHaveText([/src\/lib.rs\s*\+12\s*−3/, /ui\/src\/App.tsx\s*\+244\s*−55/]);
  await expect(detail.getByRole("region", { name: "Checks" })).toHaveCount(0);
  await shot(page, "pr-files-tab");
  await detail.getByRole("tab", { name: "Overview" }).click();
  await expect(detail.getByRole("region", { name: "Checks" })).toBeVisible();
  // R opens the comment box on the Overview, from the Files tab too.
  await filesTab.click();
  await detail.locator(".detail-main").focus();
  await page.keyboard.press("r");
  await expect(page.getByRole("textbox", { name: "Comment" })).toBeFocused();
  await expect(detail.getByRole("tab", { name: "Overview" })).toHaveAttribute("aria-selected", "true");
});

test("running checks spin in the row, the metadata strip and the check list", async ({ page }) => {
  const pr = prView(51, { check_rollup: "pending" });
  const running = { ...failedCheck(pr.head_oid), conclusion: "", status: "in_progress", step_info: { kind: "Pending" } };
  await signedIn(page, { pull_requests: [pr] }, { pr_detail: detailView(pr, { checks: [running] }) });
  await goToPrs(page);
  await expect(focusedRow(page).locator(".check-icon")).toHaveClass(/\brunning\b/);
  const detail = prDetail(page, 51);
  await expect(detail.locator(".pr-meta .check-icon")).toHaveClass(/\brunning\b/);
  await page.keyboard.press("Enter");
  await expect(detail.getByRole("region", { name: "Checks" }).locator(".check-row .check-icon")).toHaveClass(/\brunning\b/);
  // Animated unless reduced motion is asked for.
  const animation = await focusedRow(page).locator(".check-icon").evaluate((el) => getComputedStyle(el).animationName);
  expect(animation).toBe("check-icon-spin");
});

/** The box of `locator` on screen. */
async function box(page: Page, selector: string) {
  const b = await page.locator(selector).first().boundingBox();
  if (b === null) throw new Error(`${selector} has no box`);
  return b;
}

/** Whether `inner` lies inside `outer`, to the pixel. */
function inside(inner: { x: number; y: number; width: number; height: number }, outer: { x: number; y: number; width: number; height: number }) {
  return (
    inner.x >= outer.x - 0.5 &&
    inner.y >= outer.y - 0.5 &&
    inner.x + inner.width <= outer.x + outer.width + 0.5 &&
    inner.y + inner.height <= outer.y + outer.height + 0.5
  );
}

test("an empty state stays inside its own pane: nothing selected, and filters that keep nothing", async ({ page }) => {
  await signedIn(page, {
    pull_requests: [
      prView(61, { state: "merged", group: null, merged_at: "2026-12-12T12:00:00Z", title: "Merged one" }),
      prView(62, { state: "closed", group: null, closed_at: "2026-12-12T12:00:00Z", title: "Closed one" }),
    ],
  });
  await goToPrs(page);
  // Only collapsed Merged and Closed groups: the right pane says nothing is selected, inside itself.
  await expect(prList(page).getByRole("group")).toHaveText([/Merged\s*1/, /Closed\s*1/]);
  const pane = page.locator(".pr-detail-pane");
  const none = pane.getByRole("region", { name: "No pull request selected" });
  await expect(none).toBeVisible();
  expect(inside(await box(page, ".pr-detail-pane .empty-state"), await box(page, ".pr-detail-pane"))).toBe(true);
  expect((await box(page, ".pr-detail-pane .empty-state")).x).toBeGreaterThanOrEqual((await box(page, ".pr-list")).x + (await box(page, ".pr-list")).width - 0.5);
  await shot(page, "pr-empty-nothing-selected");
});

test("filters that keep no pull request show no stale detail, only the empty state in the right pane", async ({ page }) => {
  const pr = prView(63, { title: "Fix the sync loop" });
  await signedIn(page, { pull_requests: [pr] }, { pr_detail: detailView(pr) });
  await goToPrs(page);
  // Open it from the list, then filter it away.
  await page.keyboard.press("Enter");
  await expect(prDetail(page, 63)).toBeVisible();
  await page.getByRole("searchbox", { name: "Filter pull requests" }).fill("nothing matches this");
  await expect(prDetail(page, 63)).toHaveCount(0);
  const empty = page.locator(".pr-detail-pane").getByRole("region", { name: "No matching pull requests" });
  await expect(empty).toBeVisible();
  // Said once, centered in the right pane, never across the divider.
  await expect(page.getByRole("region", { name: "No matching pull requests" })).toHaveCount(1);
  const emptyBox = await box(page, ".pr-detail-pane .empty-state");
  const paneBox = await box(page, ".pr-detail-pane");
  expect(inside(emptyBox, paneBox)).toBe(true);
  expect(Math.abs(emptyBox.x + emptyBox.width / 2 - (paneBox.x + paneBox.width / 2))).toBeLessThan(2);
  await shot(page, "pr-empty-filtered");
});

test("every empty state of the screen is in the right pane, at the same height, its drawing centered", async ({ page }) => {
  const closed = prView(66, { state: "closed", group: null, closed_at: "2026-12-12T12:00:00Z" });
  const cases = [
    { title: "Loading pull requests", snapshot: {}, extra: { snapshot: PENDING } },
    { title: "No pull requests", snapshot: {} },
    { title: "No matching pull requests", snapshot: { pull_requests: [closed] }, filter: "nothing matches this" },
    { title: "No pull request selected", snapshot: { pull_requests: [closed] } },
  ];
  const heights: number[] = [];
  for (const [index, c] of cases.entries()) {
    // A fresh page for each: the mock is installed once per page.
    const tab = index === 0 ? page : await page.context().newPage();
    await signedIn(tab, c.snapshot, c.extra);
    await goToPrs(tab);
    if (c.filter !== undefined) await tab.getByRole("searchbox", { name: "Filter pull requests" }).fill(c.filter);
    const empty = tab.locator(".pr-detail-pane").getByRole("region", { name: c.title });
    await expect(empty).toBeVisible();
    // The list stays empty: nothing is said twice or in the narrow pane.
    await expect(prList(tab).getByRole("region")).toHaveCount(0);
    const pane = await box(tab, ".pr-detail-pane");
    const drawing = await box(tab, ".pr-detail-pane .empty-drawing");
    expect(Math.abs(drawing.x + drawing.width / 2 - (pane.x + pane.width / 2)), c.title).toBeLessThanOrEqual(2);
    const title = await box(tab, ".pr-detail-pane .empty-title");
    heights.push(title.y + title.height / 2);
    await shot(tab, `pr-empty-${index + 1}`);
  }
  expect(Math.max(...heights) - Math.min(...heights), `title centers ${heights.join(", ")}`).toBeLessThanOrEqual(2);
});

test("with one pane, the empty state is in the list, centered below the filters", async ({ page }) => {
  await page.setViewportSize({ width: 720, height: 600 });
  await signedIn(page, {});
  await goToPrs(page);
  await expect(prList(page).getByRole("region", { name: "No pull requests" })).toBeVisible();
  const list = await box(page, ".pr-rows");
  const drawing = await box(page, ".pr-rows .empty-drawing");
  const text = await box(page, ".pr-rows .empty-text");
  expect(Math.abs((drawing.y + text.y + text.height) / 2 - (list.y + list.height / 2))).toBeLessThanOrEqual(2);
  expect(Math.abs(drawing.x + drawing.width / 2 - (list.x + list.width / 2))).toBeLessThanOrEqual(2);
});

test("merged pull requests are purple and closed ones red, in the list and the badge", async ({ page }) => {
  const merged = prView(64, { state: "merged", group: null, merged_at: "2026-12-12T12:00:00Z", title: "Merged one" });
  const closed = prView(65, { state: "closed", group: null, closed_at: "2026-12-12T12:00:00Z", title: "Closed one" });
  await signedIn(page, { pull_requests: [merged, closed] }, { pr_detail: detailView(merged) });
  await goToPrs(page);
  const purple = await tokenRgb(page, "--pr-merged");
  const red = await tokenRgb(page, "--danger");
  expect(purple).not.toBe(await tokenRgb(page, "--accent"));
  await prList(page).getByRole("button", { name: /^Merged/ }).click();
  await prList(page).getByRole("button", { name: /^Closed/ }).click();
  const color = (selector: string) => page.locator(selector).first().evaluate((el) => getComputedStyle(el).color);
  expect(await color('[data-key="kuxyy/pard#64"] .pr-state-icon')).toBe(purple);
  expect(await color('[data-key="kuxyy/pard#65"] .pr-state-icon')).toBe(red);
  await prList(page).getByRole("option", { name: /Merged one/ }).click();
  const badge = prDetail(page, 64).locator(".pr-state-badge");
  await expect(badge).toHaveText("Merged");
  expect(await badge.locator(".pr-state-icon").evaluate((el) => getComputedStyle(el).color)).toBe(purple);
  // The pill is neutral: the state's color is the icon's alone.
  expect(await badge.evaluate((el) => getComputedStyle(el).borderTopColor)).toBe(await tokenRgb(page, "--border-default"));
});

test("the checks rollup opens a searchable popover: re-run failing, groups, provider / name and duration, Esc and outside click", async ({ page }) => {
  const pr = prView(66, { check_rollup: "failure", group: "ChecksFailed" });
  const failed = { ...failedCheck(pr.head_oid), started_at: "2026-12-12T11:21:35Z", completed_at: "2026-12-12T11:30:00Z" };
  const lint = {
    ...failedCheck(pr.head_oid),
    context_key: "check_run:556",
    name: "CI / lint",
    conclusion: "success",
    step_info: { kind: "MissingSteps" },
    started_at: "2026-12-12T11:20:00Z",
    completed_at: "2026-12-12T11:20:08Z",
  };
  const preview = {
    ...failedCheck(pr.head_oid),
    context_key: "status:vercel",
    kind: "status_context",
    name: "Preview",
    provider: "Vercel",
    conclusion: "",
    status: "in_progress",
    actions_job: null,
    step_info: { kind: "NotApplicableExternal" },
    retry_capability: { kind: "Unsupported" },
    started_at: null,
    completed_at: null,
  };
  await signedIn(page, { pull_requests: [pr] }, { pr_detail: detailView(pr, { checks: [lint, preview, failed] }) });
  await openPr(page, 66);
  const detail = prDetail(page, 66);
  const trigger = detail.locator(".pr-meta").getByRole("button", { name: "Checks failed" });
  await expect(trigger).toHaveAttribute("aria-haspopup", "dialog");
  await trigger.click();
  const popover = page.getByRole("dialog", { name: "Checks" });
  await expect(popover).toBeVisible();
  const search = popover.getByRole("combobox", { name: "Open pull request checks" });
  await expect(search).toBeFocused();
  await expect(search).toHaveAttribute("placeholder", "Open pull request checks...");
  await settled(popover);
  const popBox = await popover.boundingBox();
  expect(popBox?.width).toBe(300);
  await expect(popover.locator(".pr-popover-heading")).toHaveText(["1 failed check", "1 running check", "1 successful check"]);
  await expect(popover.getByRole("option")).toHaveText([
    "Re-run all failing checks · 1 check",
    /GitHub Actions \/ CI \/ test\s*8m 25s/,
    /Vercel \/ Preview/,
    /GitHub Actions \/ CI \/ lint\s*8s/,
  ]);
  await expect(popover.locator(".pr-popover-row .check-icon.running")).toHaveCount(1);
  await shot(page, "pr-checks-popover");

  // Search hides the headings and the re-run; nothing found says so.
  await search.fill("lint");
  await expect(popover.locator(".pr-popover-heading")).toHaveCount(0);
  await expect(popover.getByRole("option")).toHaveText([/CI \/ lint\s*8s/]);
  await search.fill("nope");
  await expect(popover).toContainText("No matching checks");

  // Esc closes, with the surface's exit motion, and gives the focus back to the trigger.
  await recordMotion(page, ".pr-popover");
  await page.keyboard.press("Escape");
  await expect.poll(() => recordedExits(page)).toEqual(["closed opacity to 0", "closed scale to 0.98"]);
  await expect(popover).toHaveCount(0);
  await expect(trigger).toBeFocused();
  await expect(detail).toBeVisible();

  // A click outside closes it.
  await trigger.click();
  await expect(popover).toBeVisible();
  await detail.getByRole("heading", { name: "PR 66", level: 1 }).click();
  await expect(popover).toHaveCount(0);

  // The re-run row re-runs the failing checks.
  await trigger.click();
  await page.keyboard.press("Enter");
  await expect(popover).toHaveCount(0);
  expect((await calls(page, "retry_failed_check")).map((c) => c.args)).toEqual([
    { prId: "PR_66", headOid: pr.head_oid, target: { kind: "ActionsRun", run_id: "20123456789" } },
  ]);

  // Asked once: the row says so and the arrows skip it. ↓ then Enter on a check shows it in the
  // Checks section, highlighted.
  await trigger.click();
  await expect(popover.getByRole("option").first()).toHaveText("Re-run requested");
  await expect(popover.getByRole("option").first()).toHaveAttribute("aria-disabled", "true");
  await page.keyboard.press("ArrowDown");
  await expect(popover.getByRole("option", { name: "Vercel / Preview" })).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("Enter");
  await expect(popover).toHaveCount(0);
  await expect(detail.getByRole("tab", { name: "Overview" })).toHaveAttribute("aria-selected", "true");
  await expect(detail.locator('.check-row[data-check="status:vercel"]')).toHaveClass(/\bhighlighted\b/);
  await expect(detail.locator('.check-row[data-check="status:vercel"]')).toBeInViewport();
});

test("Add reviewer offers the repository's people and any typed login, and the requested reviewer shows", async ({ page }) => {
  const pr = prView(67, { author: ME, requested_reviewers: [{ login: "bea", avatar_url: "", is_team: false }] });
  const other = prView(68, { author: SOMEONE });
  await signedIn(page, { pull_requests: [pr, other] }, { pr_detail: detailView(pr) });
  await goToPrs(page);
  await prList(page).getByRole("option", { name: /#67/ }).click();
  const detail = prDetail(page, 67);
  const trigger = detail.locator(".pr-meta").getByRole("button", { name: "Add reviewer" });
  await trigger.click();
  const popover = page.getByRole("dialog", { name: "Add reviewer" });
  const search = popover.getByRole("combobox", { name: "Select people" });
  await expect(search).toBeFocused();
  await settled(popover);
  expect((await popover.boundingBox())?.width).toBe(300);
  // The one already requested is checked and cannot be picked; the author is not offered.
  await expect(popover.getByRole("option")).toHaveText([/bea$/, /alex$/]);
  await expect(popover.getByRole("option", { name: "bea, requested" })).toHaveAttribute("aria-disabled", "true");
  await shot(page, "pr-add-reviewer-popover");

  // Picking a suggested person requests them and closes, focus back on the trigger.
  await search.fill("al");
  await page.keyboard.press("Enter");
  await expect(popover).toHaveCount(0);
  await expect(trigger).toBeFocused();
  expect((await calls(page, "request_pr_reviewer")).map((c) => c.args)).toEqual([{ prId: "PR_67", reviewerLogin: "alex" }]);
  await answer(page, "fetch", {
    issues: [],
    comments: [],
    pull_requests: [{ ...pr, requested_reviewers: [...pr.requested_reviewers, { login: "alex", avatar_url: "", is_team: false }] }],
  });
  await emit(page, "changed", { entity: "PullRequests", ids: ["PR_67"] });
  await expect(detail.getByRole("region", { name: "Reviews" })).toContainText("Requested: bea, alex");

  // Any GitHub login can be typed; a name that is no login offers nothing.
  await trigger.click();
  await search.fill("not a login");
  await expect(popover).toContainText("No matching reviewers");
  await search.fill("@new-dev");
  await expect(popover.getByRole("option")).toHaveText(["Request @new-dev"]);
  await popover.getByRole("option", { name: "Request @new-dev" }).click();
  await expect(popover).toHaveCount(0);
  expect((await calls(page, "request_pr_reviewer")).at(-1)?.args).toEqual({ prId: "PR_67", reviewerLogin: "new-dev" });
});

const rowMenu = (page: Page, n: number) => page.getByRole("menu", { name: `kuxyy/pard#${n}`, exact: true });
const menuItem = (page: Page, name: string) => page.getByRole("menuitem", { name, exact: true });
const rowOf = (page: Page, n: number) => prList(page).locator(`[data-key="kuxyy/pard#${n}"]`);

test("a row's context menu opens its page and copies its link and branch; Esc gives the list its keys back", async ({ page }) => {
  await signedIn(page, { pull_requests: [prView(12), prView(13)] });
  await goToPrs(page);
  await rowOf(page, 13).click({ button: "right" });
  const list = rowMenu(page, 13);
  await expect(list).toBeFocused();
  await expect(rowOf(page, 13)).toHaveAttribute("aria-selected", "true");
  await expect(list.getByRole("menuitem")).toHaveText(["Request reviewer", "Open on GitHub", "Copy link", "Copy branch name"]);
  await page.keyboard.press("Escape");
  await expect(page.getByRole("menu")).toHaveCount(0);
  await expect(prList(page)).toBeFocused();

  for (const name of ["Open on GitHub", "Copy link", "Copy branch name"]) {
    await rowOf(page, 13).click({ button: "right" });
    await menuItem(page, name).click();
    await expect(page.getByRole("menu")).toHaveCount(0);
  }
  expect((await calls(page, "open_on_github")).map((c) => c.args)).toEqual([{ url: "https://github.com/kuxyy/pard/pull/13" }]);
  expect((await calls(page, "copy_text")).map((c) => c.args)).toEqual([
    { text: "https://github.com/kuxyy/pard/pull/13" },
    { text: "agent/pr-13" },
  ]);
});

test("Request reviewer on a row opens that pull request's reviewer popover, also from the keyboard", async ({ page }) => {
  await signedIn(page, { pull_requests: [prView(12), prView(13)] }, { request_pr_reviewer: true });
  await goToPrs(page);
  await page.keyboard.press("j");
  const focused = (await focusedRow(page).getAttribute("data-key")) ?? "";
  const number = Number(focused.split("#")[1]);
  await page.keyboard.press("Shift+F10");
  await expect(rowMenu(page, number)).toBeFocused();
  await expect(menuItem(page, "Request reviewer")).toHaveClass(/active/);
  await page.keyboard.press("Enter");

  const popover = page.getByRole("dialog", { name: "Add reviewer" });
  await expect(popover.getByRole("combobox")).toBeFocused();
  await expect(prDetail(page, number)).toBeVisible();
  await page.keyboard.type("bea");
  await page.keyboard.press("Enter");
  expect((await calls(page, "request_pr_reviewer")).map((c) => c.args)).toEqual([{ prId: `PR_${number}`, reviewerLogin: "bea" }]);

  // Asked once: going back to the list and opening the row again shows no popover.
  await expect(popover).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(prList(page)).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(prDetail(page, number)).toBeVisible();
  await expect(popover).toHaveCount(0);
});

test("Request reviewer from the menu leaves the Files tab for the popover's button", async ({ page }) => {
  await signedIn(page, { pull_requests: [prView(12)] });
  await goToPrs(page);
  await page.keyboard.press("Enter");
  await prDetail(page, 12).getByRole("tab", { name: /Files/ }).click();
  await rowOf(page, 12).click({ button: "right" });
  await menuItem(page, "Request reviewer").click();
  await expect(page.getByRole("dialog", { name: "Add reviewer" }).getByRole("combobox")).toBeFocused();
  await expect(prDetail(page, 12).getByRole("tab", { name: /Overview/ })).toHaveAttribute("aria-selected", "true");
});

test("a copy the system refused says why at the row", async ({ page }) => {
  await signedIn(page, { pull_requests: [prView(12)] }, { copy_text: failure("The clipboard is busy.") });
  await goToPrs(page);
  await rowOf(page, 12).click({ button: "right" });
  await menuItem(page, "Copy link").click();
  await expect(page.getByRole("status").filter({ hasText: "The clipboard is busy." })).toBeVisible();
});
