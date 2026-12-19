import { expect, test, type Page } from "@playwright/test";
import { calls, EMPTY_SNAPSHOT, mockIpc, PARD_PLANNING, todoView } from "./tauri-mock.ts";

// A newer pard shows as one Update button at the foot of the sidebar.

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };

async function start(page: Page, update: unknown) {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"] },
    available_sources: { repos: [] },
    snapshot: { ...EMPTY_SNAPSHOT, issues: [todoView(1, "First issue")], planning: [PARD_PLANNING] },
    fetch: EMPTY_SNAPSHOT,
    check_update: update,
  });
  await page.goto("/");
  await expect(page.locator(".issue-row.active")).toBeVisible();
}

const button = (page: Page) => page.locator(".sidebar-footer").getByRole("button", { name: /^Updat/ });

test("the newest pard shows no Update button", async ({ page }) => {
  await start(page, null);
  // Asked at start (twice under React StrictMode in the dev server).
  expect((await calls(page, "check_update")).length).toBeGreaterThan(0);
  await expect(button(page)).toHaveCount(0);
});

test("on macOS, Windows or an AppImage, Update installs the new version and restarts", async ({ page }) => {
  await start(page, { version: "0.2.0", how: { kind: "Restart" } });
  await expect(button(page)).toHaveText("Update");
  await button(page).hover();
  await expect(page.getByRole("tooltip")).toHaveText("pard 0.2.0 is out. Install it and restart.");

  await button(page).click();
  await expect(button(page)).toHaveText("Updating");
  await expect(button(page)).toBeDisabled();
  expect(await calls(page, "apply_update")).toHaveLength(1);
});

test("from a .deb install, Update opens the release page", async ({ page }) => {
  await start(page, { version: "0.2.0", how: { kind: "Download", url: "https://github.com/kuxyy/pard/releases/tag/v0.2.0" } });
  await button(page).hover();
  await expect(page.getByRole("tooltip")).toHaveText("pard 0.2.0 is out. Download it from GitHub.");
  await button(page).click();
  expect(await calls(page, "apply_update")).toHaveLength(1);
  await expect(button(page)).toHaveText("Update");
});
