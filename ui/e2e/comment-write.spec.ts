import { expect, test, type Page } from "@playwright/test";
import {
  answer,
  calls,
  commentView,
  EMPTY_SNAPSHOT,
  emit,
  failure,
  issueView,
  manySnapshot,
  mockIpc,
  tokenRgb,
  snap,
} from "./tauri-mock.ts";
import { KEY_BUDGET_MS, medianOf, timeKey } from "./timing.ts";

// The comment box in the issue detail (milestone 3): R focuses it, Ctrl+Enter posts, Esc leaves
// keeping the draft; the viewer's own comments are edited in place and deleted after a question.

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };

/** Issue 1 with a comment by the viewer (`kuxyy`, the mock's default) and one by someone else. */
const MINE = { ...commentView(1, 1, "My first take", 0), author_login: "kuxyy" };
const THEIRS = commentView(2, 1, "Their take", 5);
const SNAPSHOT = {
  issues: [issueView(1, "Fix the sync loop"), issueView(2, "Second issue")],
  project_items: [],
  projects: [],
  comments: [MINE, THEIRS],
};

function signedIn(page: Page, snapshot: unknown = SNAPSHOT, extra: Record<string, unknown> = {}) {
  return mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"], projects: [] },
    available_sources: { repos: [], projects: [] },
    set_sources: null,
    sign_out: null,
    snapshot,
    fetch: EMPTY_SNAPSHOT,
    ...extra,
  });
}

const issues = (page: Page) => page.getByRole("listbox", { name: "Issues" });
const selected = (page: Page) => issues(page).locator('[role="option"][aria-selected="true"]');
const detail = (page: Page) => page.getByRole("region", { name: "Issue kuxyy/pard#1" });
const comments = (page: Page) => detail(page).locator(".comment");
const box = (page: Page) => detail(page).getByRole("textbox", { name: "Comment" });
const mod = process.platform === "darwin" ? "Meta" : "Control";

async function openIssue1(page: Page) {
  await page.goto("/");
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
  await page.keyboard.press("Enter");
  await expect(detail(page)).toBeVisible();
}

/** The `local_id` of the last post the page sent. */
async function lastLocalId(page: Page): Promise<string> {
  const post = (await calls(page, "post_comment")).at(-1)?.args as { localId: string } | undefined;
  return post?.localId ?? "";
}

test("R focuses the box, Ctrl+Enter posts and the comment shows at once, pending, by the viewer", async ({ page }) => {
  await signedIn(page);
  await openIssue1(page);
  await page.keyboard.press("r");
  await expect(box(page)).toBeFocused();
  await page.keyboard.type("Looks good to me");
  await page.keyboard.press(`${mod}+Enter`);

  await expect(comments(page)).toHaveCount(3);
  const posted = comments(page).nth(2);
  await expect(posted).toHaveAttribute("aria-label", "Comment by kuxyy");
  await expect(posted).toContainText("Looks good to me");
  await expect(posted.locator(".write-mark.sending")).toHaveAttribute("aria-label", "Saving to GitHub…");
  await expect(box(page)).toHaveValue("");
  await expect(box(page)).toBeFocused();
  const sent = (await calls(page, "post_comment")).at(-1)?.args as Record<string, string>;
  expect(sent.issueId).toBe("I_1");
  expect(sent.body).toBe("Looks good to me");
  expect(sent.localId).toMatch(/^pending:/);
  // A pending post has no id GitHub knows: it cannot be edited yet.
  await expect(posted.getByRole("button", { name: "Edit" })).toHaveCount(0);
  await detail(page).getByRole("region", { name: "Comments" }).scrollIntoViewIfNeeded();
  await snap(page, "test-results/comment-posted-pending.png");

  // GitHub confirms: the engine's comment replaces the pending one in place.
  const localId = sent.localId;
  await answer(page, "fetch", {
    ...EMPTY_SNAPSHOT,
    comments: [{ ...commentView(9001, 1, "Looks good to me", 30), author_login: "kuxyy" }],
  });
  await emit(page, "changed", { entity: "Comments", ids: [localId, "IC_9001"] });
  await expect(comments(page)).toHaveCount(3);
  await expect(comments(page).nth(2)).toContainText("Looks good to me");
  await expect(comments(page).nth(2).locator(".write-mark")).toHaveCount(0);
  await expect(comments(page).nth(2).getByRole("button", { name: "Edit" })).toBeVisible();
});

test("an existing draft loads into the box, Esc leaves keeping text and saves on close", async ({ page }) => {
  await signedIn(page, SNAPSHOT, { comment_draft: "Written yesterday" });
  await openIssue1(page);
  await expect(box(page)).toHaveValue("Written yesterday");
  expect((await calls(page, "comment_draft")).at(-1)?.args).toEqual({ issueId: "I_1" });

  await page.keyboard.press("r");
  await page.keyboard.press("End");
  await page.keyboard.type(", and today");
  await page.keyboard.press("Escape");

  await expect(detail(page)).toBeVisible();
  await expect(box(page)).not.toBeFocused();
  await expect(box(page)).toHaveValue("Written yesterday, and today");
  await expect.poll(async () => (await calls(page, "set_comment_draft")).at(-1)?.args).toEqual({
    issueId: "I_1",
    body: "Written yesterday, and today",
  });
  // The detail's keys work again: Esc now goes back to the list.
  await page.keyboard.press("Escape");
  await expect(detail(page)).toHaveCount(0);
});

test("a refused post leaves the list and its text comes back to the box with the reason", async ({ page }) => {
  await signedIn(page);
  await openIssue1(page);
  await page.keyboard.press("r");
  await page.keyboard.type("This will be refused");
  await page.keyboard.press(`${mod}+Enter`);
  await expect(comments(page)).toHaveCount(3);
  await page.keyboard.type("Typed since");
  const localId = await lastLocalId(page);

  await answer(page, "fetch", {
    ...EMPTY_SNAPSHOT,
    comments: [
      {
        ...commentView(0, 1, "This will be refused", 30),
        node_id: localId,
        author_login: "kuxyy",
        write: { state: "Rejected", reason: "Unable to create comment because issue is locked." },
      },
    ],
  });
  await emit(page, "changed", { entity: "Comments", ids: [localId] });

  await expect(comments(page)).toHaveCount(2);
  await expect(box(page)).toHaveValue("This will be refused\n\nTyped since");
  const reason = detail(page).locator(".comment-box").getByRole("alert");
  await expect(reason).toHaveText("GitHub refused the comment: Unable to create comment because issue is locked.");
  expect(await reason.evaluate((el) => getComputedStyle(el).color)).toBe(await tokenRgb(page, "--danger"));
});

test("a post the engine could not queue puts the text back and says why", async ({ page }) => {
  await signedIn(page, SNAPSHOT, { post_comment: failure("a comment needs some text") });
  await openIssue1(page);
  await page.keyboard.press("r");
  await page.keyboard.type("Lost?");
  await page.keyboard.press(`${mod}+Enter`);
  await expect(box(page)).toHaveValue("Lost?");
  await expect(detail(page).locator(".comment-box").getByRole("alert")).toContainText("a comment needs some text");
  await expect(comments(page)).toHaveCount(2);
});

test("a comment GitHub has not answered says so, and a network failure says it tries again", async ({ page }) => {
  await signedIn(page);
  await openIssue1(page);
  await answer(page, "fetch", {
    ...EMPTY_SNAPSHOT,
    comments: [
      { ...MINE, write: { state: "Retrying", error: "network: offline" } },
      { ...commentView(3, 1, "Lost answer", 20), node_id: "pending:x", author_login: "kuxyy", write: { state: "Unconfirmed" } },
    ],
  });
  await emit(page, "changed", { entity: "Comments", ids: ["IC_1", "pending:x"] });
  await expect(comments(page).nth(0).getByRole("status")).toHaveText("Not saved yet, trying again: network: offline");
  await expect(comments(page).nth(2).getByRole("status")).toContainText("checking whether it got it");
});

test("the viewer edits a comment in place with the same keys, and only their own", async ({ page }) => {
  await signedIn(page);
  await openIssue1(page);
  await expect(comments(page).nth(1).getByRole("button", { name: "Edit" })).toHaveCount(0);
  await comments(page).nth(0).getByRole("button", { name: "Edit" }).click();
  const input = comments(page).nth(0).getByRole("textbox", { name: "Edit comment" });
  await expect(input).toBeFocused();
  await expect(input).toHaveValue("My first take");

  // Esc cancels the edit and keeps the detail open.
  await page.keyboard.press("Escape");
  await expect(input).toHaveCount(0);
  await expect(detail(page)).toBeVisible();

  await comments(page).nth(0).getByRole("button", { name: "Edit" }).click();
  await page.keyboard.press("End");
  await page.keyboard.type(", revised");
  await page.keyboard.press(`${mod}+Enter`);
  await expect(comments(page).nth(0)).toContainText("My first take, revised");
  await expect(comments(page).nth(0).locator(".write-mark.sending")).toBeVisible();
  expect((await calls(page, "edit_comment")).at(-1)?.args).toEqual({ commentId: "IC_1", body: "My first take, revised" });
});

test("delete asks first; Esc keeps the comment, Delete hides it at once", async ({ page }) => {
  await signedIn(page);
  await openIssue1(page);
  await comments(page).nth(0).getByRole("button", { name: "Delete" }).click();
  const confirm = comments(page).nth(0).getByRole("group", { name: "Delete this comment?" });
  await expect(confirm.getByRole("button", { name: "Delete" })).toBeFocused();
  await snap(page, "test-results/comment-delete-confirm.png");
  await page.keyboard.press("Escape");
  await expect(confirm).toHaveCount(0);
  await expect(detail(page)).toBeVisible();
  expect(await calls(page, "delete_comment")).toEqual([]);

  await comments(page).nth(0).getByRole("button", { name: "Delete" }).click();
  await page.keyboard.press("Enter");
  await expect(comments(page)).toHaveCount(1);
  await expect(comments(page).nth(0)).toContainText("Their take");
  expect((await calls(page, "delete_comment")).at(-1)?.args).toEqual({ commentId: "IC_1" });
});

test("an edit or delete the engine rejects restores the comment and shows the reason", async ({ page }) => {
  await signedIn(page, SNAPSHOT, {
    edit_comment: failure("state.db is locked"),
    delete_comment: failure("cannot delete"),
    fetch: { issues: [], project_items: [], projects: [], comments: [MINE] },
  });
  await openIssue1(page);

  // Refused edit: rolls back via fetch and shows an alert.
  await comments(page).nth(0).getByRole("button", { name: "Edit" }).click();
  await comments(page).nth(0).getByRole("textbox", { name: "Edit comment" }).fill("Lost edit");
  await page.keyboard.press(`${mod}+Enter`);
  await expect(comments(page).nth(0)).toContainText("My first take");
  await expect(page.getByRole("alert")).toContainText("state.db is locked");

  // Refused delete: restores the comment and shows the reason.
  await comments(page).nth(0).getByRole("button", { name: "Delete" }).click();
  await page.keyboard.press("Enter");
  await expect(comments(page)).toHaveCount(2);
  await expect(comments(page).nth(0)).toContainText("My first take");
  await expect(page.getByRole("alert")).toContainText("cannot delete");
});

test("with 2,000 issues and 6,000 comments a posted comment shows in under 50 ms", async ({ page }) => {
  await signedIn(page, manySnapshot(2000, 3), {});
  await page.goto("/");
  await expect(selected(page)).toBeVisible();
  const key = (await selected(page).getAttribute("data-key")) ?? "";
  await page.keyboard.press("Enter");
  const open = page.getByRole("region", { name: `Issue ${key}` });
  await expect(open).toBeVisible();
  await page.keyboard.press("r");

  // Timed in the page: from the Ctrl+Enter keydown to the new comment in the DOM. The box
  // keeps the focus after a post, so each run types and posts another comment.
  const median = await medianOf(
    "post a comment with 2,000 issues and 6,000 comments, Ctrl+Enter to the comment in the DOM",
    async (run) => {
      const text = `Timed comment ${run}`;
      await expect(open.getByRole("textbox", { name: "Comment" })).toBeFocused();
      await page.keyboard.type(text);
      return timeKey(
        page,
        `${mod}+Enter`,
        (text) => [...document.querySelectorAll(".issue-detail .comment")].some((c) => c.textContent?.includes(text)),
        text,
      );
    },
  );
  expect(median).toBeLessThan(KEY_BUDGET_MS);
});

test("the palette edits own comments only and deletion still asks for confirmation", async ({ page }) => {
  await signedIn(page);
  await openIssue1(page);
  await expect(comments(page)).toHaveCount(2);
  for (const action of ["Edit", "Delete"]) {
    await page.keyboard.press("Control+k");
    const search = page.getByRole("combobox", { name: "Search commands" });
    await search.fill(action + " comment");
    const choices = page.getByRole("listbox", { name: "Commands" });
    await expect(choices).toContainText("My first take");
    await expect(choices).not.toContainText("Their take");
    await search.press("Enter");
    if (action === "Edit") await expect(page.getByRole("textbox", { name: "Edit comment" })).toBeFocused();
    else await expect(page.getByLabel("Delete this comment?")).toBeVisible();
    await page.keyboard.press("Escape");
  }
  expect(await calls(page, "delete_comment")).toHaveLength(0);
});
