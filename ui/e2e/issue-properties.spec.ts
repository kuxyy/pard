import { expect, test, type Page } from "@playwright/test";
import { calls, EMPTY_SNAPSHOT, milestoneView, mockIpc, PARD_PLANNING, plannedView, snap } from "./tauri-mock.ts";
import { expectHint } from "./tooltip.ts";
import { settled } from "./motion.ts";

// An issue's properties: each has its key, shown where the pointer rests, and in a half-screen
// window they are pills under the title instead of a column at the end of the page.

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };
const LONG = Array.from({ length: 60 }, (_, i) => `Paragraph ${i + 1}.`).join("\n\n");

const label = (name: string) => ({ name, color: "0075ca" });
const FULL = {
  ...plannedView(1, "Fix the sync loop", { status: ["Todo", "Planned"], priority: "P1", milestone: [1, "v1"] }),
  body: LONG,
  labels: [label("bug"), label("sync"), label("ui"), label("docs")],
};
const BARE = { ...plannedView(2, "Write the list docs", { status: ["Todo", "Planned"] }), body: "Short" };

async function open(page: Page, title: string) {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"] },
    available_sources: { repos: [] },
    snapshot: { ...EMPTY_SNAPSHOT, issues: [FULL, BARE], planning: [PARD_PLANNING], milestones: [milestoneView("kuxyy/pard", 1, "v1", "2999-01-01")] },
    fetch: EMPTY_SNAPSHOT,
    repo_issue_options: [{ repo: "kuxyy/pard", labels: FULL.labels, assignees: [] }],
  });
  await page.goto("/");
  await page.locator(".issue-row", { hasText: title }).click();
  await page.keyboard.press("Enter");
  await expect(detail(page)).toBeVisible();
}

const detail = (page: Page) => page.locator(".issue-detail");
const pills = (page: Page) => detail(page).getByRole("group", { name: "Properties" });
const field = (page: Page, edit: string) => detail(page).locator(`[data-edit="${edit}"]`);

const KEYS: [edit: string, name: string, keys: string, press: string][] = [
  ["Status", "Change status", "S", "s"],
  ["Priority", "Change priority", "P", "p"],
  ["Estimate", "Change estimate", "ShiftE", "Shift+E"],
  ["Milestone", "Change milestone", "M", "m"],
  ["Assignees", "Change assignees", "A", "a"],
  ["Labels", "Change labels", "L", "l"],
];

for (const width of [1200, 950]) {
  test.describe(`at ${width} px`, () => {
    test.use({ viewport: { width, height: 900 } });

    test("every property says its key, and the key opens its menu beside it", async ({ page }) => {
      await open(page, "Write the list docs");
      for (const [edit, name, keys, press] of KEYS) {
        const button = field(page, edit);
        await expect(button, edit).toHaveCount(1);
        await expectHint(page, button, `${name}${keys}`);
        await page.keyboard.press(press);
        const menu = page.locator(".field-menu");
        await expect(menu, edit).toBeVisible();
        await settled(menu);
        const [at, box] = [await button.boundingBox(), await menu.boundingBox()];
        if (!at || !box) throw new Error("not visible");
        const near = Math.min(Math.abs(box.y - (at.y + at.height)), Math.abs(at.y - (box.y + box.height)));
        expect(near, `${edit}: the menu touches its button`).toBeLessThan(12);
        await page.keyboard.press("Escape");
        await expect(menu).toHaveCount(0);
        await expect(detail(page)).toBeVisible();
      }
    });
  });
}

test.describe("in a half-screen window", () => {
  test.use({ viewport: { width: 950, height: 900 } });

  test("the properties are one group of pills between the title and the description", async ({ page }) => {
    await open(page, "Fix the sync loop");
    await expect(pills(page)).toBeInViewport({ ratio: 1 });
    await expect(pills(page).getByRole("button")).toHaveCount(6);
    const y = async (locator: ReturnType<Page["locator"]>) => (await locator.boundingBox())?.y ?? Number.NaN;
    expect(await y(pills(page))).toBeGreaterThan(await y(detail(page).getByRole("heading", { level: 1 })));
    expect(await y(pills(page))).toBeLessThan(await y(detail(page).getByText("Paragraph 1.", { exact: true })));
    // Once in the page, never a hidden copy.
    for (const [edit] of KEYS) await expect(field(page, edit)).toHaveCount(1);
    await expect(field(page, "Labels")).toContainText("bug");
    await expect(field(page, "Labels")).toContainText("+2");
    await expect(field(page, "Labels")).not.toContainText("docs");
    await snap(page, "test-results/issue-pills.png");
  });

  test("a property without a value shows its name", async ({ page }) => {
    await open(page, "Write the list docs");
    for (const name of ["Priority", "Estimate", "Milestone", "Assignees", "Labels"]) {
      await expect(field(page, name).locator(".pill-text")).toHaveText(name);
    }
    await expect(field(page, "Status").locator(".pill-text")).toHaveText("Todo");
    await snap(page, "test-results/issue-pills-empty.png");
  });

  test("a change from a pill leaves the page where it is", async ({ page }) => {
    await open(page, "Fix the sync loop");
    const main = detail(page).locator(".detail-main");
    const scroller = await main.evaluateHandle((el) => {
      let at: Element | null = el;
      while (at && at.scrollHeight <= at.clientHeight + 1) at = at.parentElement;
      return at ?? el;
    });
    expect(await scroller.evaluate((el) => el.scrollTop)).toBe(0);
    await page.keyboard.press("p");
    await page.locator(".field-menu").getByText("P0", { exact: true }).click();
    await expect(field(page, "Priority").locator(".pill-text")).toHaveText("P0");
    expect(await scroller.evaluate((el) => el.scrollTop)).toBe(0);
    await expect(pills(page)).toBeInViewport({ ratio: 1 });
    expect((await calls(page, "set_issue_planning")).length).toBe(1);
  });
});

test("in a wide window they stay in the column beside the text", async ({ page }) => {
  await open(page, "Fix the sync loop");
  await expect(pills(page)).toHaveCount(0);
  const side = detail(page).locator(".detail-side");
  for (const [edit] of KEYS) await expect(side.locator(`[data-edit="${edit}"]`)).toHaveCount(1);
});

test("the layout follows the window while the issue is open", async ({ page }) => {
  await open(page, "Fix the sync loop");
  await page.setViewportSize({ width: 950, height: 900 });
  await expect(pills(page)).toBeVisible();
  await page.setViewportSize({ width: 1200, height: 900 });
  await expect(pills(page)).toHaveCount(0);
  await expect(detail(page).locator(".detail-side")).toBeVisible();
});
