import { expect, test, type Page } from "@playwright/test";
import { calls, EMPTY_SNAPSHOT, mockIpc, PARD_PLANNING, plannedView } from "./tauri-mock.ts";

// A click on an issue picks it, a click on the issue it picked opens it, and an issue GitHub has
// can be deleted from its row: Delete, or Delete in its menu, after asking (owner, 2026-12-19).

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };
const TODO = ["Todo", "Planned"] as const;

const SNAPSHOT = {
  ...EMPTY_SNAPSHOT,
  issues: [
    plannedView(1, "Fix the sync loop", { status: [...TODO] }, { updated_at: "2026-12-09T05:00:00Z" }),
    plannedView(2, "Write the list docs", { status: [...TODO] }, { updated_at: "2026-12-09T04:00:00Z" }),
    plannedView(3, "Add bulk status", { status: [...TODO] }, { updated_at: "2026-12-09T03:00:00Z" }),
  ],
  planning: [PARD_PLANNING],
};

const issues = (page: Page) => page.getByRole("listbox", { name: "Issues" });
const row = (page: Page, n: number) => issues(page).locator(`[data-key="kuxyy/pard#${n}"]`);
const detail = (page: Page) => page.locator(".issue-detail");

async function start(page: Page) {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"] },
    available_sources: { repos: [] },
    snapshot: SNAPSHOT,
    fetch: EMPTY_SNAPSHOT,
  });
  await page.goto("/");
  await expect(row(page, 1)).toBeVisible();
}

test("the first click picks an issue, a second click on it opens it", async ({ page }) => {
  await start(page);

  await row(page, 2).click();
  await expect(row(page, 2)).toHaveClass(/active/);
  await expect(detail(page)).toHaveCount(0);

  // Another row: picked, not opened.
  await row(page, 3).click();
  await expect(row(page, 3)).toHaveClass(/active/);
  await expect(detail(page)).toHaveCount(0);

  // The picked row again.
  await row(page, 3).click();
  await expect(detail(page)).toBeVisible();
  await expect(detail(page)).toContainText("Add bulk status");

  // Back in the list, a double click opens an issue too.
  await page.keyboard.press("Escape");
  await expect(detail(page)).toHaveCount(0);
  await row(page, 1).dblclick();
  await expect(detail(page)).toContainText("Fix the sync loop");
});

test("Delete asks, then the issue leaves the list at once and its delete is queued", async ({ page }) => {
  await start(page);
  await row(page, 2).click();

  await page.keyboard.press("Delete");
  const dialog = page.getByRole("alertdialog", { name: "Delete kuxyy/pard#2?" });
  await expect(dialog).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect(row(page, 2)).toBeVisible();
  expect(await calls(page, "delete_issue")).toEqual([]);

  await page.keyboard.press("Delete");
  await page.keyboard.press("Enter");
  await expect(row(page, 2)).toHaveCount(0);
  expect((await calls(page, "delete_issue")).map((c) => c.args)).toEqual([{ issueId: "I_2" }]);
  // The focus moves to its neighbour.
  await expect(row(page, 3)).toHaveClass(/active/);
});

test("Delete issue in a row's menu asks the same", async ({ page }) => {
  await start(page);

  await row(page, 1).click({ button: "right" });
  await page.getByRole("menuitem", { name: /Delete issue/ }).click();
  await page.getByRole("alertdialog").getByRole("button", { name: "Delete" }).click();
  await expect(row(page, 1)).toHaveCount(0);
  expect((await calls(page, "delete_issue")).map((c) => c.args)).toEqual([{ issueId: "I_1" }]);
});
