import { expect, test, type Page } from "@playwright/test";
import { answer, calls, failure, mockIpc, snap } from "./tauri-mock.ts";

// A pull request's title and description edit where they are read, saving through `edit_pr` with
// only what changed; the viewer's own comments get Edit and Delete as an issue's do.

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };
const mod = process.platform === "darwin" ? "Meta" : "Control";
const ME = { login: "kuxyy", avatar_url: "", is_bot: false };

const PR = {
  node_id: "PR_6",
  repo: "kuxyy/pard",
  repo_id: "R_pard",
  number: 6,
  title: "PR 6",
  author: ME,
  labels: [],
  state: "open",
  is_draft: false,
  head_oid: "sha60000000",
  head_ref_name: "me/pr-6",
  head_ref_id: "REF_6",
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
  closing_issue_ids: [],
  url: "https://github.com/kuxyy/pard/pull/6",
  created_at: "2026-12-12T10:00:00Z",
  updated_at: "2026-12-12T11:06:00Z",
  merged_at: null,
  closed_at: null,
  body: "Adds the **thing** to the reader.",
  write: null,
};

const comment = (id: number, login: string, body: string) => ({
  node_id: `PRC_${id}`,
  pr_id: "PR_6",
  repo: "kuxyy/pard",
  pr_number: 6,
  author_login: login,
  author_avatar_url: "",
  body,
  created_at: "2026-12-12T11:00:00Z",
  updated_at: "2026-12-12T11:00:00Z",
  write: null,
});

const DETAIL = {
  summary: PR,
  body: "Adds the **thing** to the reader.",
  reviews: [],
  comments: [comment(1, "kuxyy", "My own note"), comment(2, "alex", "Someone else's note")],
  timeline: [],
  files: [],
  checks: [],
  load_states: {},
};

function signedIn(page: Page, detail: unknown = DETAIL) {
  return mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"] },
    available_sources: { repos: [] },
    set_sources: null,
    sign_out: null,
    snapshot: { issues: [], comments: [], pull_requests: [PR] },
    fetch: { issues: [], comments: [], pull_requests: [] },
    pr_detail: detail,
    viewer: "kuxyy",
    edit_pr: true,
    edit_comment: true,
    delete_comment: true,
  });
}

const detail = (page: Page) => page.getByRole("region", { name: "Pull request kuxyy/pard#6" });

async function openPr(page: Page) {
  await page.goto("/");
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeVisible();
  await page.keyboard.press("g");
  await page.keyboard.press("p");
  await expect(page.getByRole("listbox", { name: "Pull requests" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(detail(page)).toBeVisible();
}

test("the description edits in place, and edit_pr gets only that field", async ({ page }) => {
  await signedIn(page);
  await openPr(page);
  const reading = detail(page).getByLabel("Description");
  await expect(reading).toContainText("Adds the thing to the reader.");
  const at = await reading.getByText("reader").boundingBox();
  if (at === null) throw new Error("not on screen");
  await reading.getByText("reader").click({ position: { x: at.width - 1, y: at.height / 2 } });

  const body = detail(page).getByRole("textbox", { name: "Description" });
  await expect(body).toBeFocused();
  await expect(detail(page).getByRole("heading", { level: 1 }).or(detail(page).getByRole("textbox", { name: "Title" }))).toBeVisible();
  await snap(page, "test-results/pr-edit-in-place.png");
  await page.keyboard.type(" Twice.");
  await page.keyboard.press(`${mod}+Enter`);
  expect((await calls(page, "edit_pr")).map((c) => c.args)).toEqual([
    { prId: "PR_6", title: null, body: "Adds the **thing** to the reader. Twice." },
  ]);
});

test("E edits the title in place, and only the title is sent", async ({ page }) => {
  await signedIn(page);
  await openPr(page);
  await page.keyboard.press("e");
  const title = detail(page).getByRole("textbox", { name: "Title" });
  await expect(title).toBeFocused();
  await page.keyboard.press("ControlOrMeta+a");
  await page.keyboard.type("Better title");
  await page.keyboard.press(`${mod}+Enter`);
  expect((await calls(page, "edit_pr")).map((c) => c.args)).toEqual([{ prId: "PR_6", title: "Better title", body: null }]);
});

test("Esc leaves without sending, asking first when text was typed", async ({ page }) => {
  await signedIn(page);
  await openPr(page);
  await page.keyboard.press("e");
  await page.keyboard.press("Escape");
  await expect(detail(page).getByRole("textbox", { name: "Title" })).toHaveCount(0);
  await page.keyboard.press("e");
  await page.keyboard.type("x");
  await page.keyboard.press("Escape");
  await expect(detail(page).getByRole("alertdialog", { name: "Discard your changes?" })).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(detail(page).getByRole("textbox", { name: "Title" })).toHaveCount(0);
  expect(await calls(page, "edit_pr")).toEqual([]);
});

test("editing is offered on the first frame: the description is known from the list, before the detail is read", async ({ page }) => {
  await signedIn(page, null);
  await openPr(page);
  await expect(detail(page).getByText("Reading the description…")).toHaveCount(0);
  await expect(detail(page).getByLabel("Description")).toContainText("Adds the thing to the reader.");
  await page.keyboard.press("e");
  await expect(detail(page).getByRole("textbox", { name: "Title" })).toBeFocused();
});

test("the viewer edits and deletes their own comments, and only theirs", async ({ page }) => {
  await signedIn(page);
  await openPr(page);
  const mine = detail(page).getByRole("listitem", { name: "Comment by kuxyy" });
  const theirs = detail(page).getByRole("listitem", { name: "Comment by alex" });
  await expect(theirs.getByRole("button", { name: "Edit" })).toHaveCount(0);

  await mine.getByRole("button", { name: "Edit" }).click();
  const box = mine.getByRole("textbox", { name: "Edit comment" });
  await expect(box).toBeFocused();
  await expect(box).toHaveText("My own note");
  await page.keyboard.type(", revised");
  await page.keyboard.press(`${mod}+Enter`);
  expect((await calls(page, "edit_comment")).at(-1)?.args).toEqual({ commentId: "PRC_1", body: "My own note, revised" });

  await mine.getByRole("button", { name: "Delete" }).click();
  await expect(mine.getByRole("group", { name: "Delete this comment?" })).toBeVisible();
  await mine.getByRole("button", { name: "Delete", exact: true }).last().click();
  expect((await calls(page, "delete_comment")).at(-1)?.args).toEqual({ commentId: "PRC_1" });
  await snap(page, "test-results/pr-comments-edit.png");
});

test("at 1200 px the PR list is 320 px wide and the metadata strip is one row", async ({ page }) => {
  await signedIn(page);
  await openPr(page);
  const list = await page.locator(".pr-list").boundingBox();
  expect(list?.width).toBe(320);
  const items = await detail(page).locator(".pr-meta-item").evaluateAll((els) => els.map((el) => Math.round(el.getBoundingClientRect().top)));
  expect(items.length).toBeGreaterThan(1);
  expect(new Set(items).size).toBe(1);
});

const question = (page: Page) => detail(page).getByRole("alertdialog", { name: "Discard your changes?" });
const title = (page: Page) => detail(page).getByRole("textbox", { name: "Title" });

test("leaving a pull request with typed text asks; Save goes on only once the edit was taken", async ({ page }) => {
  await signedIn(page);
  await openPr(page);
  await answer(page, "edit_pr", failure("The edit was not queued."));
  await page.keyboard.press("e");
  await page.keyboard.type("!");
  const inbox = page.locator(".sidebar").getByRole("button", { name: "Inbox" });
  await inbox.click();
  await question(page).getByRole("button", { name: /^Save/ }).click();
  // Refused: still here, with the text and the reason.
  await expect(detail(page).getByText("The edit was not queued.")).toBeVisible();
  await expect(title(page)).toHaveValue("PR 6!");

  await answer(page, "edit_pr", true);
  await inbox.click();
  await question(page).getByRole("button", { name: /^Save/ }).click();
  await expect(page.getByRole("heading", { level: 1, name: "Inbox" })).toBeVisible();
  expect((await calls(page, "edit_pr")).map((c) => c.args)).toEqual([
    { prId: "PR_6", title: "PR 6!", body: null },
    { prId: "PR_6", title: "PR 6!", body: null },
  ]);
});

test("a filter that hides the pull request being edited keeps its text open", async ({ page }) => {
  await page.setViewportSize({ width: 1500, height: 900 });
  await signedIn(page);
  await openPr(page);
  await page.keyboard.press("e");
  await page.keyboard.type("!");
  await page.getByRole("searchbox", { name: "Filter pull requests" }).fill("nothing matches this");
  await expect(page.getByRole("listbox", { name: "Pull requests" }).getByRole("option")).toHaveCount(0);
  await expect(title(page)).toHaveValue("PR 6!");
});

// The breadcrumbs' line is the bar's: only a question at the narrowest window reaches the first crumb.
test("the bar moves nothing and covers none of the pull request's own buttons, at rest or while it asks", async ({ page }) => {
  for (const width of [1500, 950, 720]) {
    await page.setViewportSize({ width, height: 900 });
    await signedIn(page);
    await openPr(page);
    const reading = await detail(page).getByRole("heading", { level: 1 }).boundingBox();
    await page.keyboard.press("e");
    const field = await title(page).boundingBox();
    expect(Math.abs((field?.y ?? 0) - (reading?.y ?? 0)), `the title stays put at ${width} px`).toBeLessThanOrEqual(2);
    await page.keyboard.type("!");
    const covered = () => detail(page).evaluate((root) => {
      const bar = root.querySelector(".edit-bar");
      return [...root.querySelectorAll("button, a, select")].filter((el) => {
        const { left, top, width: w, height: h } = el.getBoundingClientRect();
        if (w === 0 || bar === null || bar.contains(el) || el.closest(".pr-crumbs") !== null) return false;
        const at = document.elementFromPoint(left + w / 2, top + h / 2);
        return at !== null && bar.contains(at);
      }).map((el) => el.getAttribute("aria-label") ?? el.textContent);
    });
    expect(await covered(), `at ${width} px`).toEqual([]);
    await page.keyboard.press("Escape");
    await expect(question(page)).toBeVisible();
    expect(await covered(), `asking, at ${width} px`).toEqual([]);
    await question(page).getByRole("button", { name: /^Discard/ }).click();
  }
});
