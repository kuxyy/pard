import { expect, test, type Page } from "@playwright/test";
import { EMPTY_SNAPSHOT, inboxView, issueView, itemView, mockIpc, ROADMAP } from "./tauri-mock.ts";

// Tooltips (docs/design.md › Tooltip): a button shows its shortcut only there, and a cut-off row
// title reads in full on hover.

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };
const LONG =
  "Investigate why the background sync loop keeps re-reading every Project item after a confirmed write, " +
  "on every repository the Reader has been given, and stop it without losing the items it has not seen yet";

async function start(page: Page) {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"], projects: [{ id: ROADMAP.id, title: ROADMAP.title }] },
    available_sources: { repos: [], projects: [] },
    create_project_checked: false,
    refresh_project_workflows: null,
    snapshot: {
      ...EMPTY_SNAPSHOT,
      issues: [issueView(1, LONG), issueView(2, "Second issue")],
      project_items: [1, 2].map((id) => itemView(id, ROADMAP.id, { Status: "Todo" })),
      projects: [ROADMAP],
      inbox: [inboxView("201", "Review the sidebar", "2026-12-09T10:00:00Z")],
    },
    fetch: EMPTY_SNAPSHOT,
  });
  await page.goto("/");
  await expect(page.locator(".issue-row.active")).toBeVisible();
}

const sidebar = (page: Page, name: string) => page.locator(".sidebar").getByRole("button", { name });
const printed = (page: Page) => page.locator('button kbd, [role="button"] kbd');
const row = (page: Page, n: number) => page.locator(".issue-row").nth(n);

async function shot(page: Page, name: string) {
  await page.screenshot({ path: test.info().outputPath(`${name}.png`) });
}

test("no page prints a shortcut inside a button", async ({ page }) => {
  await start(page);
  await expect(printed(page)).toHaveCount(0);

  // The selection bar and the issue detail.
  await page.keyboard.press("x");
  await expect(page.getByRole("toolbar", { name: "Bulk actions" })).toBeVisible();
  await expect(printed(page)).toHaveCount(0);
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await expect(page.locator(".issue-detail")).toBeVisible();
  await expect(printed(page)).toHaveCount(0);
  await page.keyboard.press("e");
  await expect(page.getByRole("button", { name: "Save" })).toBeVisible();
  await expect(printed(page)).toHaveCount(0);
  await page.keyboard.press("Escape");

  await sidebar(page, "Inbox").click();
  await expect(page.getByRole("listbox", { name: "Inbox" })).toBeVisible();
  await expect(printed(page)).toHaveCount(0);
  for (const [entry, region] of [
    ["Releases", "Releases"],
    ["Actions", "Actions"],
  ] as const) {
    await sidebar(page, entry).click();
    await expect(page.getByRole("region", { name: region, exact: true })).toBeVisible();
    await expect(printed(page)).toHaveCount(0);
  }
  await sidebar(page, "Pull requests").click();
  await expect(page.getByRole("listbox", { name: "Pull requests" })).toBeVisible();
  await expect(printed(page)).toHaveCount(0);
  await sidebar(page, "Sources").click();
  await expect(page.getByRole("heading", { name: "Sources" })).toBeVisible();
  await expect(printed(page)).toHaveCount(0);
});

test("a button shows its keys in the tooltip on keyboard focus", async ({ page }) => {
  await start(page);
  await sidebar(page, "Inbox").click();
  const hidden = page.getByRole("button", { name: "Show hidden" });
  await expect(page.getByRole("listbox", { name: "Inbox" })).toBeFocused();
  await page.keyboard.press("Shift+Tab");
  await expect(hidden).toBeFocused();
  const tooltip = page.getByRole("tooltip");
  await expect(tooltip.locator("kbd.key")).toHaveText(["Shift", "H"]);
  await expect(hidden).toHaveAccessibleDescription("Show hidden Shift H");
  await shot(page, "inbox-show-hidden");
});

test("a cut-off row title reads in full on hover, and one that fits shows nothing", async ({ page }) => {
  await start(page);
  await row(page, 0).locator(".issue-title").hover();
  const tooltip = page.getByRole("tooltip");
  await expect(tooltip).toHaveText(LONG);
  // Wrapped inside the window.
  const box = await tooltip.boundingBox();
  expect(box?.width).toBeLessThanOrEqual(360);
  expect(box?.height).toBeGreaterThan(27);
  await shot(page, "issue-row-title");

  await page.mouse.move(0, 0);
  await expect(tooltip).toHaveCount(0);
  await page.clock.install();
  await row(page, 1).locator(".issue-title").hover();
  await page.clock.runFor(1000);
  await expect(tooltip).toHaveCount(0);
});

test("the issue detail toolbar keeps its keys in tooltips", async ({ page }) => {
  await start(page);
  await page.keyboard.press("Enter");
  const close = page.getByRole("button", { name: "Close issue" });
  await close.hover();
  await expect(page.getByRole("tooltip").locator("kbd.key")).toHaveText(["Shift", "C"]);
  await shot(page, "issue-detail-toolbar");
});

test("the first tooltip waits, a neighbour comes at once, and a pause starts over", async ({ page }) => {
  await start(page);
  await page.clock.install();
  await page.clock.pauseAt(Date.now() + 60_000);
  const tooltip = page.getByRole("tooltip");
  await sidebar(page, "Inbox").hover();
  await page.clock.runFor(499);
  await expect(tooltip).toHaveCount(0);
  await page.clock.runFor(1);
  await expect(tooltip).toContainText("Inbox");
  await expect(tooltip).toHaveCSS("transition-property", "opacity, scale");

  // No time passes on the page's clock: it is there without the delay, and without motion.
  await sidebar(page, "Releases").hover();
  await expect(tooltip).toContainText("Releases");
  await expect(tooltip).toHaveCSS("transition-duration", "0s");
  // The one before it is not left fading beside it.
  // Read once, with no retry: a retry would outlast the exit motion it must not have.
  expect(await page.locator(".tooltip:visible").count()).toBe(1);

  await page.mouse.move(600, 400);
  await expect(page.locator(".tooltip")).toHaveCount(0);
  await page.clock.runFor(301);
  await sidebar(page, "Actions").hover();
  await page.clock.runFor(499);
  await expect(tooltip).toHaveCount(0);
  await page.clock.runFor(1);
  await expect(tooltip).toContainText("Actions");
});

test("a tooltip is a small surface with outlined keys in the UI font", async ({ page }) => {
  await start(page);
  await sidebar(page, "Inbox").hover();
  const tooltip = page.getByRole("tooltip");
  await expect(tooltip).toHaveCSS("border-radius", "8px");
  await expect(tooltip).toHaveCSS("border-top-width", "1px");
  await expect(tooltip).toHaveCSS("font-size", "12px");
  const key = tooltip.locator("kbd.key").first();
  await expect(key).toHaveCSS("font-family", /^"Inter Variable"/);
  await expect(key).toHaveCSS("font-size", "12px");
  await expect(key).toHaveCSS("border-top-width", "1px");
  await expect(key).toHaveCSS("border-radius", "4px");
  await expect(key).toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
});
