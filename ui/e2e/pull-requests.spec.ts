import { expect, test, type Page } from "@playwright/test";
import { answer, calls, emit, failure, issueView, mockIpc } from "./tauri-mock.ts";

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
  await expect(hints.locator(".hint")).toHaveText(["R comment", "V review", "M merge", "Esc back"]);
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

/** The PR list's `fetch` answer, with these PRs. */
const prFetch = (...prs: Record<string, unknown>[]) => ({
  issues: [],
  project_items: [],
  projects: [],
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
  await expect(box).toHaveValue("Ship it after the rename");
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
  await expect(box).toHaveValue("Thanks");
});

test("re-running a failed check asks for its run at the head shown; an external status cannot be re-run", async ({ page }) => {
  const pr = prView(13, { check_rollup: "failure", group: "FailingChecks" });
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
  await expect(prDetail(page, 14).locator(".state-badge")).toHaveText("Open");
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
  await expect(prDetail(page, 15).locator(".state-badge")).toHaveText("Merged");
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
  await expect(page.getByRole("textbox", { name: "Review text" })).toHaveValue("Fine by me");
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
