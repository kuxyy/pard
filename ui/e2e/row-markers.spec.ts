import { expect, test, type Page } from "@playwright/test";
import { calls, EMPTY_SNAPSHOT, mockIpc, PARD_PLANNING, plannedView } from "./tauri-mock.ts";
import { issueFilter } from "./select.ts";

// A click on a row's priority or status opens that field's menu, and a row changed in pard stays
// where it was until an issue is opened, the view or a filter changes (owner, 2026-12-19).

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };
const TODO = ["Todo", "Planned"] as const;
const DOING = ["In progress", "Started"] as const;

const SNAPSHOT = {
  ...EMPTY_SNAPSHOT,
  issues: [
    plannedView(1, "Fix the sync loop", { status: [...TODO], priority: "P2" }, { updated_at: "2026-12-09T05:00:00Z" }),
    plannedView(2, "Write the list docs", { status: [...TODO], priority: "P2" }, { updated_at: "2026-12-09T04:00:00Z" }),
    plannedView(3, "Add bulk status", { status: [...DOING], priority: "P1" }, { updated_at: "2026-12-09T03:00:00Z" }),
  ],
  planning: [PARD_PLANNING],
};

const issues = (page: Page) => page.getByRole("listbox", { name: "Issues" });
const row = (page: Page, n: number) => issues(page).locator(`[data-key="kuxyy/pard#${n}"]`);
const menu = (page: Page) => page.locator(".field-menu");
const order = (page: Page) =>
  issues(page).locator('[role="option"]').evaluateAll((rows) => rows.map((r) => r.getAttribute("data-key")));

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

test("a click on the status opens its menu; the row keeps its place until an issue is opened", async ({ page }) => {
  await start(page);
  const before = await order(page);

  await row(page, 1).locator(".row-status").click();
  await expect(menu(page)).toBeVisible();
  await menu(page).getByRole("option").filter({ hasText: "In progress" }).click();
  await expect(menu(page)).toBeHidden();
  expect((await calls(page, "set_issue_planning")).map((c) => c.args)).toEqual([
    { issueIds: ["I_1"], change: { kind: "Status", name: "In progress" } },
  ]);
  // Its marker and description say the new status, but the row is still in Todo, where it was.
  await expect(row(page, 1).locator(".row-status")).toHaveAttribute("aria-label", "In progress");
  await expect(row(page, 1)).toHaveAttribute("aria-description", /^In progress/);
  expect(await order(page)).toEqual(before);

  // A wrong pick is undone in place.
  await row(page, 1).locator(".row-status").click();
  await menu(page).getByRole("option").filter({ hasText: "Done" }).click();
  await expect(row(page, 1).locator(".row-status")).toHaveAttribute("aria-label", "Done");
  expect(await order(page)).toEqual(before);

  // Opening an issue lets the rows settle: Done comes after In progress.
  await row(page, 2).dblclick();
  await page.keyboard.press("Escape");
  await expect.poll(() => order(page)).toEqual(["kuxyy/pard#2", "kuxyy/pard#3", "kuxyy/pard#1"]);
});

test("a click on the priority opens its menu; a filtered row stays until the filter changes", async ({ page }) => {
  await start(page);
  await (await issueFilter(page, "Filter by priority")).click();
  await page.getByRole("option", { name: "P2", exact: true }).click();
  await expect(row(page, 3)).toBeHidden();
  // The filter menu closes, and its chip stays.
  await page.keyboard.press("Escape");
  await expect(page.getByRole("button", { name: "Remove filter Priority: P2" })).toBeVisible();

  await row(page, 2).locator(".priority-marker").click();
  await expect(menu(page)).toBeVisible();
  await menu(page).getByRole("option").filter({ hasText: "P1" }).click();
  expect((await calls(page, "set_issue_planning")).map((c) => c.args)).toEqual([
    { issueIds: ["I_2"], change: { kind: "Priority", name: "P1" } },
  ]);
  // No longer P2, still shown, so it can be put back.
  await expect(row(page, 2).locator(".priority-marker")).toHaveAttribute("aria-label", "P1");
  await expect(row(page, 2)).toBeVisible();

  await (await issueFilter(page, "Filter by priority")).click();
  await page.getByRole("option", { name: "Any priority", exact: true }).click();
  await (await issueFilter(page, "Filter by priority")).click();
  await page.getByRole("option", { name: "P2", exact: true }).click();
  await expect(row(page, 2)).toBeHidden();
});
