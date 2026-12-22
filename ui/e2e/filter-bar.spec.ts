import { expect, test, type Locator, type Page } from "@playwright/test";
import { EMPTY_SNAPSHOT, mockIpc, PARD_PLANNING, plannedView, snap } from "./tauri-mock.ts";
import { chooseView, issueFilter, pickOption, viewButton } from "./select.ts";

// The bar over the issues (2026-12-21): what narrows the list is at the left, the controls are at
// the right, and "Create view" is the only pill at rest.

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };

async function start(page: Page) {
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
    },
    fetch: EMPTY_SNAPSHOT,
  });
  await page.goto("/");
  await expect(page.locator(".issue-row.active")).toBeVisible();
}

const bar = (page: Page) => page.locator(".issue-list .filters");
const field = (page: Page) => bar(page).locator("input").first();
const create = (page: Page) => bar(page).getByRole("button", { name: "Create view" });
const filter = (page: Page) => bar(page).getByRole("button", { name: /^Filter/ });
const box = async (locator: Locator) => {
  const b = await locator.boundingBox();
  if (!b) throw new Error("not visible");
  return { ...b, right: b.x + b.width, middle: b.y + b.height / 2 };
};

for (const width of [1200, 950]) {
  test(`at ${width} px: the field at the left; Create view, filter and view at the right, on one line`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await start(page);
    const all = await box(bar(page));
    const [typed, pill, funnel, view] = [await box(field(page)), await box(create(page)), await box(filter(page)), await box(viewButton(page))];
    expect(typed.x).toBeLessThan(all.x + 40);
    expect(pill.x).toBeGreaterThan(all.x + all.width / 2);
    expect(pill.right).toBeLessThanOrEqual(funnel.x);
    expect(funnel.right).toBeLessThanOrEqual(view.x);
    expect(all.right - view.right, "the view button ends the bar").toBeLessThan(24);
    for (const b of [pill, funnel, view]) expect(Math.abs(b.middle - typed.middle)).toBeLessThan(2);
    expect(await bar(page).evaluate((node) => node.scrollWidth <= node.clientWidth)).toBe(true);
    await snap(page, `test-results/filter-bar-${width}.png`);
  });
}

test("Create view is the only button with words; filter and view are two icons of one size", async ({ page }) => {
  await start(page);
  const words = await bar(page).getByRole("button").evaluateAll((all) => all.map((b) => (b as HTMLElement).innerText.trim()).filter((t) => t !== ""));
  expect(words).toEqual(["Create view"]);
  const [funnel, view] = [await box(filter(page)), await box(viewButton(page))];
  expect([funnel.width, funnel.height]).toEqual([view.width, view.height]);
  expect(view.width).toBe(view.height);
  await expect(viewButton(page)).toHaveAccessibleName("View: List");
});

test("the view icon is the drawing of the view on screen", async ({ page }) => {
  await start(page);
  const drawing = () => viewButton(page).locator("svg").first().innerHTML();
  const list = await drawing();
  await chooseView(page, "Board");
  expect(await drawing()).not.toBe(list);
});

test("a filter that is on shows as a chip beside the field, and the button counts it", async ({ page }) => {
  await start(page);
  await pickOption(await issueFilter(page, "Priority"), "P1");
  await page.keyboard.press("Escape");
  await expect(filter(page)).toHaveAccessibleName("Filter, 1 on");
  const chip = await box(bar(page).getByRole("button", { name: /^Remove filter/ }));
  expect(chip.x).toBeGreaterThan((await box(field(page))).x);
  expect(chip.right).toBeLessThan((await box(create(page))).x);
  await bar(page).getByRole("button", { name: /^Remove filter/ }).click();
  await expect(filter(page)).toHaveAccessibleName("Filter");
});
