import { expect, test, type Locator, type Page } from "@playwright/test";
import { EMPTY_SNAPSHOT, milestoneView, mockIpc, PARD_PLANNING, pardProjectView, plannedView } from "./tauri-mock.ts";
import { settled } from "./motion.ts";

// Issue #44: a menu a button opens touches that button, grows from it and stays whole inside the
// window, wherever the button is.

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };
const MARGIN = 8;

async function start(page: Page) {
  const projects = [pardProjectView("pp_1", "Core", ["kuxyy/pard"])];
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"] },
    available_sources: { repos: [] },
    snapshot: {
      ...EMPTY_SNAPSHOT,
      issues: [
        plannedView(1, "Fix the sync loop", { status: ["Todo", "Planned"], priority: "P1" }),
        plannedView(2, "Write the docs", { status: ["Todo", "Planned"] }),
      ],
      planning: [PARD_PLANNING],
      milestones: [milestoneView("kuxyy/pard", 1, "v1", "2999-01-01")],
      pard_projects: projects,
    },
    fetch: { ...EMPTY_SNAPSHOT, pard_projects: projects },
    repo_issue_options: [{ repo: "kuxyy/pard", labels: [{ name: "bug", color: "d73a4a" }], assignees: [] }],
  });
  await page.goto("/");
  await expect(page.locator(".issue-row.active")).toBeVisible();
}

/** Opens `surface` and checks where it is against `button` and what it grows from. */
async function growsFrom(name: string, button: Locator, surface: Locator, open: () => Promise<void> = () => button.click()) {
  await open();
  await expect(surface, name).toBeVisible();
  await settled(surface);
  const at = await button.boundingBox();
  if (!at) throw new Error(`${name}: the button is gone`);
  const seen = await surface.evaluate((el) => {
    const { left, top, right, bottom, width, height } = el.getBoundingClientRect();
    const [x = 0, y = 0] = getComputedStyle(el).transformOrigin.split(" ").map(parseFloat);
    return { left, top, right, bottom, width, height, x, y, view: { width: innerWidth, height: innerHeight } };
  });
  // Whole inside the window.
  expect(seen.left, `${name}: left edge`).toBeGreaterThanOrEqual(0);
  expect(seen.top, `${name}: top edge`).toBeGreaterThanOrEqual(0);
  expect(seen.right, `${name}: right edge`).toBeLessThanOrEqual(seen.view.width);
  expect(seen.bottom, `${name}: bottom edge`).toBeLessThanOrEqual(seen.view.height);
  // It touches its button wherever it fits above or below it.
  const roomBelow = seen.view.height - MARGIN - (at.y + at.height) - 4;
  const roomAbove = at.y - MARGIN - 4;
  const below = seen.height <= roomBelow || roomBelow >= roomAbove;
  if (seen.height <= Math.max(roomBelow, roomAbove)) {
    const gap = below ? seen.top - (at.y + at.height) : at.y - seen.bottom;
    expect(gap, `${name}: distance from its button`).toBeGreaterThanOrEqual(0);
    expect(gap, `${name}: distance from its button`).toBeLessThanOrEqual(8);
  }
  // It grows from the edge facing the button, at the button's middle or as near as the box goes.
  expect(Math.abs(seen.y - (below ? 0 : seen.height)), `${name}: grows from the edge facing the button`).toBeLessThan(2);
  const middle = Math.min(Math.max(at.x + at.width / 2 - seen.left, 0), seen.width);
  expect(Math.abs(seen.x - middle), `${name}: grows from the button's middle`).toBeLessThan(3);
}

const WINDOWS = { wide: { width: 1200, height: 800 }, "half-screen": { width: 950, height: 900 }, short: { width: 1000, height: 420 } };
for (const [size, viewport] of Object.entries(WINDOWS)) {
  test.describe(size, () => {
    test.use({ viewport });

    test("the issue list's menus, and the sidebar's", async ({ page }) => {
      await start(page);
      const bar = page.locator(".issue-list .filters");
      await growsFrom("filter", bar.getByRole("button", { name: "Filter", exact: true }), page.locator(".filter-pop-panel"));
      await page.keyboard.press("Escape");
      await growsFrom("view", bar.locator(".view-menu-button"), page.getByRole("menu", { name: "View" }));
      await page.keyboard.press("Escape");
      await growsFrom("brand", page.locator(".sidebar").getByRole("button", { name: "pard menu" }), page.getByRole("menu", { name: "App menu" }));
    });

    test("an issue's property menus, by click and by key", async ({ page }) => {
      await start(page);
      await page.keyboard.press("Enter");
      const detail = page.locator(".issue-detail");
      await expect(detail).toBeVisible();
      const menu = page.locator(".field-menu");
      for (const [edit, key] of [["Status", "s"], ["Priority", "p"], ["Estimate", "Shift+E"], ["Milestone", "m"], ["Assignees", "a"], ["Labels", "l"]] as const) {
        const button = detail.locator(`[data-edit="${edit}"]`);
        await button.scrollIntoViewIfNeeded();
        for (const [how, open] of [["click", () => button.click()], ["key", () => page.keyboard.press(key)]] as const) {
          await growsFrom(`${edit} by ${how}`, button, menu, open);
          await page.keyboard.press("Escape");
          await expect(menu).toHaveCount(0);
        }
      }
    });

    test("the icon picker of a new view", async ({ page }) => {
      await start(page);
      await page.getByRole("button", { name: "Create view" }).click();
      const dialog = page.getByRole("dialog", { name: /view$/i });
      await expect(dialog).toBeVisible();
      await settled(dialog);
      await growsFrom("icon picker", dialog.getByRole("button", { name: /icon: / }), page.locator(".icon-picker-panel"));
      // Nothing cuts it: the dialog's body scrolls, and the panel is painted over it.
      const painted = await page.locator(".icon-picker-panel").evaluate((panel) => {
        const { left, top, right, bottom } = panel.getBoundingClientRect();
        const corners = [[left + 12, top + 12], [right - 12, top + 12], [left + 12, bottom - 12], [right - 12, bottom - 12]] as const;
        return corners.map(([x, y]) => panel.contains(document.elementFromPoint(x, y)));
      });
      expect(painted).toEqual([true, true, true, true]);
    });
  });
}

test("an open menu follows its button when the window changes size", async ({ page }) => {
  await start(page);
  const button = page.locator(".view-menu-button");
  await button.click();
  const menu = page.getByRole("menu", { name: "View" });
  await settled(menu);
  await page.setViewportSize({ width: 980, height: 700 });
  await expect
    .poll(async () => {
      const [at, box] = [await button.boundingBox(), await menu.boundingBox()];
      return at && box ? Math.round(Math.abs(at.x + at.width - (box.x + box.width))) : null;
    })
    .toBeLessThan(2);
});
