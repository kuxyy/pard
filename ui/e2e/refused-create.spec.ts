import { expect, test, type Page } from "@playwright/test";
import { calls, EMPTY_SNAPSHOT, issueView, mockIpc, milestoneView, snap, todoView, PARD_PLANNING } from "./tauri-mock.ts";

// A new issue GitHub refused (decision log 2026-12-11, a refused create): Enter on it, in the
// list or the detail, opens the new-issue form again with what it was made with and GitHub's
// reason; Delete discards it, after asking.

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };
const REASON = "Issues are disabled for this repo";

const REFUSED = {
  ...issueView(0, "Crash on start"),
  node_id: "new-refused",
  body: "Steps",
  updated_at: "",
  write: { state: "Rejected", reason: REASON },
};
const REFUSED_KEY = "kuxyy/pard#new-refused";

/** What `refused_create` answers for it: In progress, P1, estimate M, milestone v1 and the bug label. */
const AS_MADE = {
  repo: "kuxyy/pard",
  title: "Crash on start",
  body: "Steps",
  planning: { status: "In progress", priority: "P1", effort: "M", milestone: "v1" },
  labels: ["bug"],
  reason: REASON,
};

const SNAPSHOT = {
  ...EMPTY_SNAPSHOT,
  issues: [todoView(1, "Fix the sync loop"), todoView(2, "Write the list docs"), REFUSED],
  planning: [PARD_PLANNING],
  milestones: [milestoneView("kuxyy/pard", 1, "v1", "2999-01-01")],
};

function start(page: Page) {
  return mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"] },
    available_sources: { repos: [] },
    set_sources: null,
    sign_out: null,
    snapshot: SNAPSHOT,
    fetch: EMPTY_SNAPSHOT,
    refused_create: AS_MADE,
    discard_issue: null,
  });
}

const issues = (page: Page) => page.getByRole("listbox", { name: "Issues" });
const selected = (page: Page) => issues(page).locator('[role="option"][aria-selected="true"]');
const row = (page: Page, key: string) => issues(page).locator(`[data-key="${key}"]`);
const detail = (page: Page) => page.locator(".issue-detail");
const form = (page: Page) => page.getByRole("dialog", { name: "New issue" });
const confirm = (page: Page) => page.getByRole("alertdialog", { name: "Discard this new issue?" });

async function focusRefused(page: Page) {
  await page.goto("/");
  await expect(issues(page)).toBeVisible();
  await row(page, REFUSED_KEY).click();
  await expect(selected(page)).toHaveAttribute("data-key", REFUSED_KEY);
}

test("Enter on a refused new issue opens the form with what it was made with and why; Ctrl+Enter makes it again in its place", async ({
  page,
}) => {
  await start(page);
  await focusRefused(page);

  await page.keyboard.press("Enter");

  await expect(form(page)).toBeVisible();
  await expect(detail(page)).toHaveCount(0);
  const title = form(page).getByRole("textbox", { name: "Title" });
  await expect(title).toBeFocused();
  await expect(title).toHaveValue("Crash on start");
  await expect(form(page).getByRole("textbox", { name: "Description" })).toHaveText("Steps", { useInnerText: true });
  await expect(form(page).getByRole("combobox", { name: "Repository" })).toHaveAttribute("data-value", "kuxyy/pard");
  await expect(form(page).getByRole("combobox", { name: "Status" })).toHaveText("In progress");
  await expect(form(page).getByRole("combobox", { name: "Priority" })).toHaveText("P1");
  await expect(form(page).getByRole("combobox", { name: "Estimate" })).toHaveText("M");
  await expect(form(page).getByRole("combobox", { name: "Milestone" })).toHaveText("v1");
  await expect(form(page).getByRole("button", { name: "Remove label bug" })).toBeVisible();
  await expect(form(page).getByRole("alert")).toHaveText(`GitHub refused this issue: ${REASON}`);
  expect((await calls(page, "refused_create"))[0]?.args).toEqual({ issueId: "new-refused" });
  await snap(page, "test-results/refused-create-form.png");

  await page.keyboard.type("Crash on start, again");
  await page.keyboard.press("Control+Enter");

  await expect(form(page)).toHaveCount(0);
  await expect(row(page, REFUSED_KEY)).toHaveCount(0);
  const made = issues(page).locator('[data-key^="kuxyy/pard#new-"]');
  await expect(made).toHaveCount(1);
  await expect(made).toContainText("Crash on start, again");
  await expect(made).toHaveAttribute("aria-selected", "true");
  await expect(issues(page)).toBeFocused();
  const [call] = await calls(page, "create_issue");
  const args = call?.args as Record<string, unknown>;
  expect(args.temporaryId).not.toBe("new-refused");
  expect(args).toMatchObject({
    repo: "kuxyy/pard",
    title: "Crash on start, again",
    body: "Steps",
    planning: { status: "In progress", priority: "P1", effort: "M", milestone: "v1" },
    labels: ["bug"],
    replaces: "new-refused",
  });
  expect(await calls(page, "discard_issue")).toEqual([]);
});

test("Enter in the detail of a refused new issue opens the form; discarding the form discards the issue", async ({ page }) => {
  await start(page);
  await focusRefused(page);
  await row(page, REFUSED_KEY).dblclick();
  await expect(detail(page)).toHaveAttribute("aria-label", `Issue ${REFUSED_KEY}`);

  await page.keyboard.press("Enter");
  await expect(form(page)).toBeVisible();
  await expect(form(page).getByRole("textbox", { name: "Title" })).toBeFocused();

  // Esc asks first: the text would be lost. Esc again keeps editing.
  await page.keyboard.press("Escape");
  await expect(form(page).getByRole("alertdialog", { name: "Discard this issue?" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(form(page).getByRole("textbox", { name: "Title" })).toBeFocused();
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");

  await expect(form(page)).toHaveCount(0);
  await expect(detail(page)).toHaveCount(0);
  await expect(row(page, REFUSED_KEY)).toHaveCount(0);
  await expect(issues(page)).toBeFocused();
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#2");
  expect((await calls(page, "discard_issue")).map((c) => c.args)).toEqual([{ issueId: "new-refused" }]);
  expect(await calls(page, "create_issue")).toEqual([]);
});

test("Delete on a refused new issue asks first; Esc keeps it, Enter discards it and the focus moves to its neighbour", async ({
  page,
}) => {
  await start(page);
  await focusRefused(page);

  await page.keyboard.press("Delete");
  await expect(confirm(page)).toBeVisible();
  await expect(confirm(page).getByRole("button", { name: "Discard" })).toBeFocused();
  await snap(page, "test-results/refused-create-discard.png");
  await page.keyboard.press("Escape");

  await expect(confirm(page)).toHaveCount(0);
  await expect(selected(page)).toHaveAttribute("data-key", REFUSED_KEY);
  await expect(issues(page)).toBeFocused();
  expect(await calls(page, "discard_issue")).toEqual([]);

  await page.keyboard.press("Delete");
  await page.keyboard.press("Enter");

  await expect(confirm(page)).toHaveCount(0);
  await expect(row(page, REFUSED_KEY)).toHaveCount(0);
  // It was the last issue: the focus goes to the one before it.
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#2");
  await expect(issues(page)).toBeFocused();
  expect((await calls(page, "discard_issue")).map((c) => c.args)).toEqual([{ issueId: "new-refused" }]);
});

test("Delete in the detail discards a refused new issue and goes back to the list; on an issue on GitHub it asks to delete it", async ({
  page,
}) => {
  await start(page);
  await page.goto("/");
  await expect(issues(page)).toBeVisible();
  const deleteIssue = page.getByRole("alertdialog", { name: "Delete kuxyy/pard#1?" });
  await row(page, "kuxyy/pard#1").click();
  await page.keyboard.press("Delete");
  await expect(confirm(page)).toHaveCount(0);
  await expect(deleteIssue).toBeVisible();
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await expect(detail(page)).toHaveAttribute("aria-label", "Issue kuxyy/pard#1");
  await page.keyboard.press("Delete");
  await expect(confirm(page)).toHaveCount(0);
  await expect(deleteIssue).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(deleteIssue).toHaveCount(0);
  await expect(form(page)).toHaveCount(0);
  expect(await calls(page, "delete_issue")).toEqual([]);
  expect(await calls(page, "refused_create")).toEqual([]);
  await page.keyboard.press("Escape");

  await row(page, REFUSED_KEY).dblclick();
  await page.keyboard.press("Delete");
  await confirm(page).getByRole("button", { name: "Discard" }).click();

  await expect(detail(page)).toHaveCount(0);
  await expect(row(page, REFUSED_KEY)).toHaveCount(0);
  await expect(issues(page)).toBeFocused();
  expect((await calls(page, "discard_issue")).map((c) => c.args)).toEqual([{ issueId: "new-refused" }]);
});

test("made again from the detail, the detail shows the new issue in its place", async ({ page }) => {
  await start(page);
  await focusRefused(page);
  await row(page, REFUSED_KEY).dblclick();
  await expect(detail(page)).toHaveAttribute("aria-label", `Issue ${REFUSED_KEY}`);

  await page.keyboard.press("Enter");
  await expect(form(page).getByRole("textbox", { name: "Title" })).toBeFocused();
  await page.keyboard.press("Control+Enter");

  await expect(form(page)).toHaveCount(0);
  await expect(detail(page)).toHaveAttribute("aria-label", /^Issue kuxyy\/pard#new-(?!refused)/);
  const args = (await calls(page, "create_issue"))[0]?.args as Record<string, unknown>;
  await expect(detail(page)).toHaveAttribute("aria-label", `Issue kuxyy/pard#${String(args.temporaryId)}`);
  expect(args.replaces).toBe("new-refused");
});
