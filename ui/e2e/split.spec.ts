import { expect, test, type Page } from "@playwright/test";
import { AVATAR, calls, EMPTY_SNAPSHOT, mockIpc, PARD_PLANNING, plannedView } from "./tauri-mock.ts";
import { THEMES } from "./themes.ts";
import { chooseView, viewButton } from "./select.ts";

// The Split view (docs/design.md › Split): the list on the left and the issue under the keys on
// the right, as on the Pull requests page. Too narrow for both, one pane shows at a time.

const SNAPSHOT = {
  ...EMPTY_SNAPSHOT,
  issues: [
    plannedView(1, "Fix the sync loop", { status: ["Todo", "Planned"], priority: "P1" }, {
      body: "The loop **stalls** after a rate limit.",
      labels: [{ name: "bug", color: "d73a4a" }],
      assignees: [{ login: "octocat", avatar_url: AVATAR }],
      updated_at: "2026-12-09T12:00:00Z",
    }),
    plannedView(2, "Write the list docs", { status: ["Todo", "Planned"] }, { body: "Docs for the **list**.", updated_at: "2026-12-08T12:00:00Z" }),
    plannedView(3, "Sync status bar", { status: ["In progress", "Started"], priority: "P0" }, { body: "A bar.", updated_at: "2026-12-07T12:00:00Z" }),
  ],
  planning: [PARD_PLANNING],
};

async function start(page: Page, size = { width: 1500, height: 900 }, snapshot: Record<string, unknown> = SNAPSHOT, appearance?: string) {
  await page.setViewportSize(size);
  await mockIpc(page, {
    app_info: { name: "pard", header: "less noise. more progress.", version: "0.1.0" },
    auth_state: true,
    ...(appearance === undefined ? {} : { appearance: { theme: appearance, ui_font: null, mono_font: null, themes: [] } }),
    sources: { repos: ["kuxyy/pard"] },
    available_sources: { repos: [] },
    snapshot,
    fetch: EMPTY_SNAPSHOT,
  });
  await page.goto("/");
  await expect(page.locator(".issue-row.active")).toBeVisible();
}

const list = (page: Page) => page.getByRole("listbox", { name: "Issues" });
const active = (page: Page) => list(page).locator(".issue-row.active");
const detail = (page: Page) => page.locator(".issue-detail");

async function openSplit(page: Page, size?: { width: number; height: number }) {
  await start(page, size);
  await chooseView(page, "Split");
}

test("the view menu has Split, its button's tooltip names its key, and G D goes there from the list", async ({ page }) => {
  await start(page);
  await viewButton(page).hover();
  const tip = page.getByRole("tooltip");
  await expect(tip).toContainText("Split");
  await expect(tip).toContainText("D");
  await page.mouse.move(0, 0);
  await viewButton(page).click();
  await expect(page.getByRole("menuitemradio", { name: "Split" })).toHaveAccessibleDescription("The list beside the issue open");
  await page.keyboard.press("Escape");
  await expect(viewButton(page)).toBeFocused();
  await page.getByRole("listbox", { name: "Issues" }).focus();
  await page.keyboard.press("g");
  await page.keyboard.press("d");
  await expect(viewButton(page)).toHaveAccessibleName("View: Split");
  await expect(detail(page)).toBeVisible();
  await page.keyboard.press("g");
  await page.keyboard.press("l");
  await expect(viewButton(page)).toHaveAccessibleName("View: List");
  await expect(detail(page)).toHaveCount(0);
});

test("wide: the list is on the left and the focused issue on the right, side by side", async ({ page }) => {
  await openSplit(page);
  await expect(detail(page)).toHaveAttribute("aria-label", "Issue kuxyy/pard#1");
  await expect(detail(page)).toContainText("Fix the sync loop");
  const listBox = await page.locator(".issue-list .issue-view").boundingBox();
  const detailBox = await detail(page).boundingBox();
  expect(listBox && detailBox && listBox.x + listBox.width <= detailBox.x).toBe(true);
  // Both are in view at once and the list is not covered.
  await expect(page.locator(".issue-list")).toBeVisible();
  await expect(page.locator(".issue-list")).not.toHaveClass(/covered/);
  // The list's column grows with the window, up to 480 px (a third of this workspace).
  expect(listBox?.width).toBeGreaterThan(360);
  expect(listBox?.width).toBeLessThanOrEqual(480);
  // The filter bar runs over both panes, to the detail's right edge.
  const bar = await page.locator(".issue-list .filters").boundingBox();
  expect(bar && detailBox && Math.abs(bar.x + bar.width - (detailBox.x + detailBox.width))).toBeLessThan(2);
  expect(bar && detailBox && bar.y + bar.height <= detailBox.y).toBe(true);
});

test("J and K move the list and the detail follows, with the keys staying in the list", async ({ page }) => {
  await openSplit(page);
  await page.keyboard.press("j");
  await expect(active(page)).toHaveAttribute("data-key", "kuxyy/pard#2");
  await expect(detail(page)).toHaveAttribute("aria-label", "Issue kuxyy/pard#2");
  await expect(detail(page)).toContainText("Docs for the list.");
  await page.keyboard.press("j");
  await expect(detail(page)).toHaveAttribute("aria-label", "Issue kuxyy/pard#3");
  await page.keyboard.press("k");
  await page.keyboard.press("k");
  await expect(detail(page)).toHaveAttribute("aria-label", "Issue kuxyy/pard#1");
  // The list keeps the focus: the detail did not take it.
  await expect(list(page)).toBeFocused();
});

test("a click on a row shows that issue beside the list", async ({ page }) => {
  await openSplit(page);
  await list(page).locator('[data-key="kuxyy/pard#3"]').click();
  await expect(detail(page)).toHaveAttribute("aria-label", "Issue kuxyy/pard#3");
  await expect(list(page)).toBeFocused();
});

test("Enter gives the keys to the detail, J and K then walk the issues, Esc returns to the list", async ({ page }) => {
  await openSplit(page);
  await page.keyboard.press("Enter");
  await expect(page.locator(".issue-detail .detail-main")).toBeFocused();
  await expect(page.locator(".issue-list")).toBeVisible();
  await page.keyboard.press("j");
  await expect(detail(page)).toHaveAttribute("aria-label", "Issue kuxyy/pard#2");
  await expect(active(page)).toHaveAttribute("data-key", "kuxyy/pard#2");
  await page.keyboard.press("Escape");
  await expect(list(page)).toBeFocused();
  await expect(detail(page)).toHaveAttribute("aria-label", "Issue kuxyy/pard#2");
  await page.keyboard.press("j");
  await expect(detail(page)).toHaveAttribute("aria-label", "Issue kuxyy/pard#3");
});

test("a filter that leaves nothing says no issue is selected, with nothing in the detail", async ({ page }) => {
  await openSplit(page);
  await page.getByRole("searchbox", { name: "Filter by title" }).fill("zzz");
  await expect(page.getByRole("region", { name: "No issue selected" })).toBeVisible();
  await expect(detail(page)).toHaveCount(0);
});

test("the detail beside the list opens from memory: no request to GitHub, no read of the issue", async ({ page }) => {
  await openSplit(page);
  const before = (await calls(page, "fetch")).length;
  await page.keyboard.press("j");
  await expect(detail(page)).toHaveAttribute("aria-label", "Issue kuxyy/pard#2");
  expect((await calls(page, "fetch")).length).toBe(before);
});

test("narrow: Split is the list alone, Enter opens the issue alone and Esc brings the list back", async ({ page }) => {
  await openSplit(page, { width: 950, height: 1042 });
  await expect(viewButton(page)).toHaveAccessibleName("View: Split");
  await expect(detail(page)).toHaveCount(0);
  await expect(page.locator(".issue-list")).toBeVisible();
  await page.keyboard.press("j");
  await page.keyboard.press("Enter");
  await expect(detail(page)).toHaveAttribute("aria-label", "Issue kuxyy/pard#2");
  await expect(page.locator(".issue-list")).toHaveClass(/covered/);
  await page.keyboard.press("Escape");
  await expect(detail(page)).toHaveCount(0);
  await expect(active(page)).toHaveAttribute("data-key", "kuxyy/pard#2");
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
});

test("resizing from narrow to wide brings the second pane in and keeps the focused issue", async ({ page }) => {
  await openSplit(page, { width: 950, height: 1042 });
  await page.keyboard.press("j");
  await page.setViewportSize({ width: 1500, height: 900 });
  await expect(detail(page)).toHaveAttribute("aria-label", "Issue kuxyy/pard#2");
  await expect(active(page)).toHaveAttribute("data-key", "kuxyy/pard#2");
});

for (const [name, size] of [["wide", { width: 1500, height: 900 }], ["950", { width: 950, height: 1042 }]] as const) {
  test(`picture: the split at ${name}`, async ({ page }) => {
    test.skip(process.env.E2E_SCREENSHOTS !== "1", "review pictures: set E2E_SCREENSHOTS=1");
    const dark = THEMES.find((t) => t.kind === "dark");
    await start(page, size, SNAPSHOT, dark?.name);
    await chooseView(page, "Split");
    await page.keyboard.press("j");
    if (size.width > 1000) await expect(page.locator(".issue-detail")).toHaveAttribute("aria-label", "Issue kuxyy/pard#2");
    else await expect(active(page)).toHaveAttribute("data-key", "kuxyy/pard#2");
    await page.screenshot({ path: test.info().outputPath(`view-split-${name}.png`) });
    if (size.width <= 1000) {
      // One pane at a time: Enter shows the issue alone.
      await page.keyboard.press("Enter");
      await expect(page.locator(".issue-detail")).toBeVisible();
      await page.screenshot({ path: test.info().outputPath(`view-split-${name}-detail.png`) });
    }
  });
}
