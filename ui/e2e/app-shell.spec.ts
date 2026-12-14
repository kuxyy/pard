import { expect, test, type Page } from "@playwright/test";
import {
  answer,
  calls,
  EMPTY_SNAPSHOT,
  emit,
  inboxView,
  issueView,
  itemView,
  mockIpc,
  ROADMAP,
} from "./tauri-mock.ts";
import { settled } from "./motion.ts";

// The app shell (docs/design.md › App shell): one sidebar for every signed-in page, with the
// shortcuts in tooltips and the sync status at its foot.

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };

async function start(page: Page, given: Record<string, unknown> = {}) {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"], projects: [{ id: ROADMAP.id, title: ROADMAP.title }] },
    available_sources: { repos: [], projects: [] },
    create_project_checked: false,
    refresh_project_workflows: null,
    snapshot: {
      ...EMPTY_SNAPSHOT,
      issues: [issueView(1, "First issue"), issueView(2, "Second issue")],
      project_items: [1, 2].map((id) => itemView(id, ROADMAP.id, { Status: "Todo" })),
      projects: [ROADMAP],
      inbox: [inboxView("201", "Review the sidebar", "2026-12-09T10:00:00Z")],
    },
    fetch: EMPTY_SNAPSHOT,
    ...given,
  });
  await page.goto("/");
  await expect(page.locator(".issue-row.active")).toBeVisible();
}

const sidebar = (page: Page) => page.locator(".sidebar");
const item = (page: Page, name: string) => sidebar(page).getByRole("button", { name });
const current = (page: Page) => sidebar(page).locator('[aria-current="page"]');

/** Focuses a sidebar control the way a keyboard user does: with Tab. */
async function tabTo(page: Page, name: string) {
  const target = item(page, name);
  for (let i = 0; i < 30; i++) {
    await page.keyboard.press("Shift+Tab");
    if (await target.evaluate((el) => el === document.activeElement)) return;
  }
  throw new Error(`Tab never reached ${name}`);
}

test("every page opens from the sidebar, which marks it as current", async ({ page }) => {
  await start(page);
  await expect(current(page)).toHaveText("Issues");

  await item(page, "Inbox").click();
  await expect(page.getByRole("listbox", { name: "Inbox" })).toBeFocused();
  await expect(current(page)).toHaveText("Inbox1");

  await item(page, "Pull requests").click();
  await expect(page.getByRole("listbox", { name: "Pull requests" })).toBeVisible();
  await expect(current(page)).toHaveText("Pull requests");

  await item(page, "Releases").click();
  await expect(page.getByRole("region", { name: "Releases", exact: true })).toBeVisible();
  await expect(current(page)).toHaveText("Releases");

  await item(page, "Actions").click();
  await expect(page.getByRole("region", { name: "Actions", exact: true })).toBeVisible();
  await expect(current(page)).toHaveText("Actions");

  await item(page, "Sources").click();
  await expect(page.getByRole("heading", { name: "Sources" })).toBeVisible();
  await expect(current(page)).toHaveText("Sources");

  await item(page, "Issues").click();
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeFocused();
  await expect(current(page)).toHaveText("Issues");
  // One frame: the pages bring no <main> of their own.
  await expect(page.locator("main")).toHaveCount(1);
});

test("the board and the detail are still Issues, and G L goes back to the list", async ({ page }) => {
  await start(page);
  await page.keyboard.press("g");
  await page.keyboard.press("b");
  await expect(page.getByRole("listbox", { name: "Issues board" })).toBeVisible();
  await expect(current(page)).toHaveText("Issues");
  await page.keyboard.press("g");
  await page.keyboard.press("l");
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeVisible();
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.locator(".issue-detail")).toBeVisible();
  await expect(current(page)).toHaveText("Issues");
});

test("a shortcut shows in the tooltip on focus, never inside a sidebar button", async ({ page }) => {
  await start(page);
  await expect(sidebar(page).locator("button kbd")).toHaveCount(0);

  await tabTo(page, "Inbox");
  const tooltip = page.getByRole("tooltip");
  await expect(tooltip.locator("kbd.key")).toHaveText(["G", "N"]);
  await expect(item(page, "Inbox")).toHaveAccessibleDescription("Inbox G N");
  await page.keyboard.press("Escape");
  await expect(tooltip).toHaveCount(0);

  await page.keyboard.press("Tab");
  await expect(item(page, "Issues")).toBeFocused();
  await expect(tooltip.locator("kbd.key")).toHaveText(["G", "I", "G", "L", "G", "B"]);
  // Inside the window, beside the sidebar.
  await settled(tooltip);
  const box = await tooltip.boundingBox();
  expect(box?.x).toBeGreaterThanOrEqual(200);

  await tabTo(page, "Sync now");
  await expect(tooltip.locator("kbd.key")).toHaveText([/^(Ctrl|⌘)$/, "R"]);
});

test("Commands opens the palette here, or on Issues from a page without one", async ({ page }) => {
  await start(page);
  await item(page, "Commands").click();
  const search = page.getByRole("combobox", { name: "Search commands" });
  await expect(search).toBeFocused();
  await page.keyboard.press("Escape");

  await item(page, "Releases").click();
  await item(page, "Commands").click();
  await expect(search).toBeFocused();
  await expect(current(page)).toHaveText("Issues");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeFocused();
});

test("Ctrl+, opens the sources from any page", async ({ page }) => {
  await start(page);
  await item(page, "Actions").click();
  await page.keyboard.press("Control+Comma");
  await expect(page.getByRole("heading", { name: "Sources" })).toBeVisible();
});

test("Appearance is marked while its editor is open, and the keys go back to the list", async ({ page }) => {
  await start(page);
  await item(page, "Appearance").click();
  await expect(page.getByRole("dialog", { name: "Appearance" })).toBeVisible();
  await expect(item(page, "Appearance")).toHaveAttribute("aria-current", "true");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeFocused();
});

test("Documents is there, disabled, and says when it arrives", async ({ page }) => {
  await start(page);
  const documents = item(page, "Documents");
  await expect(documents).toHaveAttribute("aria-disabled", "true");
  await expect(documents).toContainText("Soon");
  await documents.click({ force: true });
  await expect(current(page)).toHaveText("Issues");
  await page.mouse.move(700, 300);
  await documents.hover();
  await expect(page.getByRole("tooltip")).toHaveText("Documents arrive in milestone 11");
});

test("the i says what is synced, turns danger on a failed read, and the card can be dismissed", async ({ page }) => {
  await start(page);
  const info = item(page, "Sync status");
  await expect(info).not.toHaveClass(/failed/);
  await info.hover();
  const popover = page.getByRole("tooltip");
  await expect(popover).toContainText("Syncing 1 repository and 1 Project.");
  await expect(popover).toContainText("2 issues loaded.");
  await expect(popover).toContainText("Waiting for the first read.");
  await expect(popover).toContainText("0 ids changed since start.");
  await expect(page.locator(".notice-card")).toHaveCount(0);

  await emit(page, "sync-status", { rest_requests: 1, graphql_points: 0, failures: ["issues of kuxyy/pard: timeout"] });
  await expect(popover).toContainText("Last read: 1 REST request, 0 GraphQL points.");
  await expect(info).toHaveClass(/failed/);
  const card = page.locator(".notice-card");
  await expect(card).toContainText("1 read failed");
  await card.getByRole("button", { name: "Close failed reads" }).click();
  await expect(card).toHaveCount(0);

  // The same failure again stays quiet; a new one brings the card back.
  await emit(page, "sync-status", { rest_requests: 1, graphql_points: 0, failures: ["issues of kuxyy/pard: timeout"] });
  await expect(card).toHaveCount(0);
  await emit(page, "sync-status", {
    rest_requests: 2,
    graphql_points: 0,
    failures: ["issues of kuxyy/pard: timeout", "links of kuxyy/pard: not found"],
  });
  await expect(card).toContainText("2 reads failed");
});

test("the first read opens over the page without moving it, pins on click and closes on Esc", async ({ page }) => {
  await start(page);
  await expect(item(page, "Initial read")).toHaveCount(0);
  // With the detail open, to see that the popover's Esc leaves it alone.
  await page.keyboard.press("Enter");
  await expect(page.locator(".issue-detail")).toBeVisible();
  await emit(page, "initial-read-progress", {
    reads: [
      { what: "issues of kuxyy/pard", phase: "Done", pages: 2, pages_total: 2, items: 150 },
      { what: "links of kuxyy/pard", phase: "Reading", pages: 1, pages_total: 4, items: 100 },
    ],
  });
  const ring = item(page, "Initial read: 63%");
  const content = page.locator(".app-content");
  const before = await content.boundingBox();

  await ring.click();
  const popover = page.getByRole("dialog", { name: "Reading progress" });
  await expect(popover.getByRole("listitem")).toHaveCount(2);
  await expect(ring).toHaveAttribute("aria-expanded", "true");
  expect(await content.boundingBox()).toEqual(before);
  // Pinned: the pointer leaving does not close it.
  await page.mouse.move(700, 300);
  await expect(popover).toBeVisible();

  await page.keyboard.press("Escape");
  await expect(popover).toHaveCount(0);
  await expect(ring).toHaveAttribute("aria-expanded", "false");
  await expect(page.locator(".issue-detail")).toBeVisible();

  await ring.click();
  await page.locator(".issue-detail .detail-title").click();
  await expect(popover).toHaveCount(0);

  await emit(page, "initial-read-progress", { reads: [] });
  await expect(ring).toHaveCount(0);
});

test("a dialog of the page holds the sidebar; sign out stays reachable", async ({ page }) => {
  await start(page);
  await page.keyboard.press("c");
  await expect(page.locator(".new-issue")).toBeVisible();
  for (const name of ["Inbox", "Issues", "Releases", "Commands", "Sync now", "Appearance"]) {
    await expect(item(page, name)).toBeDisabled();
  }
  await expect(item(page, "Sign out")).toBeEnabled();
});

test("the sidebar's Sync now asks the engine once", async ({ page }) => {
  await start(page);
  await item(page, "Sync now").click();
  await expect.poll(async () => (await calls(page, "refresh_now")).length).toBe(1);
});

test("the first setup of the sources has the whole window, without the sidebar", async ({ page }) => {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: [], projects: [] },
    available_sources: { repos: [], projects: [] },
  });
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "Sources" })).toBeVisible();
  await expect(sidebar(page)).toHaveCount(0);
  await answer(page, "available_sources", { repos: [], projects: [] });
});
