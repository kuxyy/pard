import { test, expect, type Page } from "@playwright/test";
import { answer, calls, deferred, EMPTY_SNAPSHOT, mockIpc, settle, waiting, todoView, PARD_PLANNING } from "./tauri-mock.ts";

// "Sync now" (Issue #33): Ctrl+R, the sidebar button and the command palette each ask the engine
// to run its free probes at once, and the webview never reloads the page.

async function start(page: Page) {
  await mockIpc(page, {
    app_info: { name: "pard", header: "less noise. more progress.", version: "0.1.0" },
    auth_state: true,
    sources: { repos: ["kuxyy/pard"] },
    snapshot: {
      ...EMPTY_SNAPSHOT,
      issues: [todoView(1, "First issue"), todoView(2, "Second issue")],
      planning: [PARD_PLANNING],
    },
    fetch: EMPTY_SNAPSHOT,
  });
  await page.goto("/");
  await expect(page.locator(".issue-row.active")).toBeVisible();
  // Set after load: a reload would start a new page without it.
  await page.evaluate(() => ((window as unknown as { __notReloaded: boolean }).__notReloaded = true));
}

const notReloaded = (page: Page) =>
  page.evaluate(() => (window as unknown as { __notReloaded?: boolean }).__notReloaded === true);

test("Ctrl+R syncs now without reloading the page", async ({ page }) => {
  await start(page);
  await page.keyboard.press("Control+r");
  await expect.poll(async () => (await calls(page, "refresh_now")).length).toBe(1);
  expect(await notReloaded(page)).toBe(true);
  await expect(page.locator(".issue-row.active")).toBeVisible();
});

test("the Sync now menu item says Syncing until the engine answers", async ({ page }) => {
  await start(page);
  await answer(page, "refresh_now", deferred("refresh_now"));
  await page.locator(".sidebar").getByRole("button", { name: "pard menu" }).click();
  await page.getByRole("menuitem", { name: /Sync now/ }).click();
  await expect.poll(() => waiting(page, "refresh_now")).toBe(1);
  await page.locator(".sidebar").getByRole("button", { name: "pard menu" }).click();
  await expect(page.getByRole("menuitem", { name: /Syncing…/ })).toHaveAttribute("aria-busy", "true");
  await settle(page, "refresh_now", null);
  await expect(page.getByRole("menuitem", { name: /Sync now/ })).toBeVisible();
  await expect(page.getByRole("menuitem", { name: /Sync now/ })).toHaveAttribute("aria-busy", "false");
  expect(await calls(page, "refresh_now")).toHaveLength(1);
  expect(await notReloaded(page)).toBe(true);
});

test("the command palette syncs now", async ({ page }) => {
  await start(page);
  await page.keyboard.press("Control+k");
  const search = page.getByRole("combobox", { name: "Search commands" });
  await search.fill("sync now");
  await search.press("Enter");
  await expect(search).toHaveCount(0);
  await expect.poll(async () => (await calls(page, "refresh_now")).length).toBe(1);
  expect(await notReloaded(page)).toBe(true);
});
