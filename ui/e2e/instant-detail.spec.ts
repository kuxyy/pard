import { expect, test, type Page } from "@playwright/test";
import { calls, deferred, issueView, mockIpc, settle } from "./tauri-mock.ts";

// Opening a pull request never waits (architecture rule 10): its description is in the list's
// snapshot, so the first frame has it; a detail already read whole asks for nothing; a stale one
// shows at once and is revalidated with one read of everything.

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };
const BODY = "Adds the **instant** detail.";

function prView(number: number, body = BODY) {
  return {
    node_id: `PR_${number}`,
    repo: "kuxyy/pard",
    repo_id: "R_pard",
    number,
    title: `PR ${number}`,
    author: { login: "octo-agent[bot]", avatar_url: "", is_bot: true },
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
    updated_at: "2026-12-12T11:00:00Z",
    merged_at: null,
    closed_at: null,
    body,
    write: null,
  };
}

function detailView(pr: ReturnType<typeof prView>, fresh: boolean) {
  return {
    summary: pr,
    body: pr.body,
    reviews: [],
    comments: [],
    timeline: [],
    files: [],
    checks: [],
    load_states: {},
    fresh,
  };
}

async function open(page: Page, pr: ReturnType<typeof prView>, answers: Record<string, unknown>) {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"] },
    available_sources: { repos: [] },
    snapshot: { issues: [issueView(1)], comments: [], pull_requests: [pr] },
    fetch: { issues: [], comments: [], pull_requests: [] },
    ...answers,
  });
  await page.goto("/");
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeVisible();
  await page.keyboard.press("g");
  await page.keyboard.press("p");
  await expect(page.getByRole("listbox", { name: "Pull requests" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("region", { name: "Pull request kuxyy/pard#6" })).toBeVisible();
}

test("a pull request opens with its description on the first frame, before the detail is read", async ({ page }) => {
  const pr = prView(6);
  // The detail read never answers: what shows comes from the list's snapshot alone.
  await open(page, pr, { pr_detail: deferred("pr_detail") });
  const description = page.getByLabel("Description");
  await expect(description).toContainText("Adds the instant detail.");
  await expect(description.getByText("Reading the description…")).toHaveCount(0);
  await page.screenshot({ path: test.info().outputPath("first-frame-with-description.png") });
  await settle(page, "pr_detail", detailView(pr, true));
  await expect(description).toContainText("Adds the instant detail.");
});

test("a detail read whole at the PR's current update asks for nothing, not even after the preview dwell", async ({ page }) => {
  const pr = prView(6);
  // The page's own clock: the dwell passes when the test says so, not by waiting.
  await page.clock.install();
  await open(page, pr, { pr_detail: detailView(pr, true) });
  await expect(page.getByLabel("Description")).toContainText("Adds the instant detail.");
  await page.clock.runFor(2_000);
  expect(await calls(page, "request_pr_detail_all")).toHaveLength(0);
  expect(await calls(page, "request_pr_detail")).toHaveLength(0);
});

test("a stale detail shows at once and is revalidated with one read of everything", async ({ page }) => {
  const pr = prView(6);
  await open(page, pr, { pr_detail: detailView(pr, false) });
  await expect(page.getByLabel("Description")).toContainText("Adds the instant detail.");
  await expect.poll(async () => (await calls(page, "request_pr_detail_all")).length).toBe(1);
  const [call] = await calls(page, "request_pr_detail_all");
  expect(call?.args).toEqual({ prId: "PR_6", force: false });
  expect(await calls(page, "request_pr_detail")).toHaveLength(0);
});

test("the description edits in place on the first frame, from the list's body, before any detail is read", async ({ page }) => {
  const pr = prView(6);
  await open(page, pr, { pr_detail: deferred("pr_detail"), edit_pr: true });
  const region = page.getByRole("region", { name: "Pull request kuxyy/pard#6" });
  await page.keyboard.press("e");
  await expect(region.getByRole("textbox", { name: "Title" })).toBeFocused();
  await region.getByLabel("Description").click();
  const body = region.getByRole("textbox", { name: "Description" });
  await expect(body).toContainText("Adds the instant detail.");
  await page.keyboard.press("Escape");
});
