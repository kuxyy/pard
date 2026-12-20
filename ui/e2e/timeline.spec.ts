import { expect, test, type Page } from "@playwright/test";
import { AVATAR, EMPTY_SNAPSHOT, milestoneView, mockIpc, PARD_PLANNING, plannedView } from "./tauri-mock.ts";
import { THEMES } from "./themes.ts";
import { viewButton, chooseView } from "./select.ts";

// The Timeline view (docs/design.md › Timeline): issues on a horizontal axis at their milestone's
// due date, grouped as the list, with the ones that have no date in a last group.

const DAY = 86_400_000;
const iso = (offset: number) => new Date(Date.now() + offset * DAY).toISOString().slice(0, 10);

const SNAPSHOT = {
  ...EMPTY_SNAPSHOT,
  issues: [
    plannedView(1, "Fix the sync loop", { status: ["Todo", "Planned"], priority: "P1", milestone: [1, "Cycle A"] }, {
      labels: [{ name: "bug", color: "d73a4a" }],
      assignees: [{ login: "octocat", avatar_url: AVATAR }],
      updated_at: "2026-12-09T12:00:00Z",
    }),
    plannedView(2, "Write the list docs", { status: ["Todo", "Planned"], milestone: [2, "Cycle B"] }, { updated_at: "2026-12-08T12:00:00Z" }),
    plannedView(3, "Sync status bar", { status: ["In progress", "Started"], priority: "P0", milestone: [1, "Cycle A"] }, { updated_at: "2026-12-07T12:00:00Z" }),
    plannedView(4, "A milestone with no date", { status: ["Todo", "Planned"], milestone: [3, "Someday"] }, { updated_at: "2026-12-06T12:00:00Z" }),
    plannedView(5, "No milestone at all", { status: ["Backlog", "Backlog"] }, { updated_at: "2026-12-05T12:00:00Z" }),
    plannedView(6, "Late and still open", { status: ["In progress", "Started"], milestone: [4, "Missed"] }, { updated_at: "2026-12-04T12:00:00Z" }),
  ],
  planning: [PARD_PLANNING],
  milestones: [
    milestoneView("kuxyy/pard", 1, "Cycle A", iso(10)),
    milestoneView("kuxyy/pard", 2, "Cycle B", iso(17)),
    milestoneView("kuxyy/pard", 3, "Someday"),
    milestoneView("kuxyy/pard", 4, "Missed", iso(-5)),
  ],
};

async function start(page: Page, snapshot: Record<string, unknown> = SNAPSHOT, appearance?: string) {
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

const issues = (page: Page) => page.getByRole("listbox", { name: "Issues" });
const row = (page: Page, n: number) => issues(page).locator(`[data-key="kuxyy/pard#${n}"]`);
const point = (page: Page, n: number) => row(page, n).getByTestId("timeline-point");
const active = (page: Page) => issues(page).locator(".issue-row.active");
const groups = (page: Page) => issues(page).locator(".group-row .group-name");

async function openTimeline(page: Page, snapshot: Record<string, unknown> = SNAPSHOT) {
  await start(page, snapshot);
  await chooseView(page, "Timeline");
  await expect(issues(page)).toHaveClass(/timeline/);
}

const left = async (locator: ReturnType<typeof point>) => (await locator.boundingBox())?.x ?? Number.NaN;

test("the view menu has Timeline, the button wears it once chosen, and its tooltip names the key", async ({ page }) => {
  await start(page);
  await expect(viewButton(page)).toHaveAccessibleName("View: List");
  await viewButton(page).hover();
  const tip = page.getByRole("tooltip");
  await expect(tip).toContainText("Timeline");
  await expect(tip).toContainText("G");
  await expect(tip).toContainText("T");
  await page.mouse.move(0, 0);
  await viewButton(page).click();
  const item = page.getByRole("menuitemradio", { name: "Timeline" });
  await expect(item).toHaveAccessibleDescription("Issues on their milestone's due date");
  await item.click();
  await expect(viewButton(page)).toHaveAccessibleName("View: Timeline");
  await expect(issues(page)).toHaveClass(/timeline/);
});

test("G T goes to the timeline and G L back to the list", async ({ page }) => {
  await start(page);
  await page.keyboard.press("g");
  await page.keyboard.press("t");
  await expect(issues(page)).toHaveClass(/timeline/);
  await page.keyboard.press("g");
  await page.keyboard.press("l");
  await expect(issues(page)).not.toHaveClass(/timeline/);
});

test("a point sits at its milestone's due date: a day is 24 px at the week zoom, and 6 px at the month zoom", async ({ page }) => {
  await openTimeline(page);
  // Cycle B is a week after Cycle A.
  const week = (await left(point(page, 2))) - (await left(point(page, 1)));
  expect(week).toBeCloseTo(7 * 24, 0);
  // Issues of one milestone sit on one date.
  expect(await left(point(page, 3))).toBeCloseTo(await left(point(page, 1)), 0);
  await expect(point(page, 1)).toHaveAttribute("data-day", iso(10));
  await page.getByRole("button", { name: "Months", exact: true }).click();
  await expect(page.getByRole("button", { name: "Months", exact: true })).toHaveAttribute("aria-pressed", "true");
  const month = (await left(point(page, 2))) - (await left(point(page, 1)));
  expect(month).toBeCloseTo(7 * 6, 0);
});

test("the axis shows months, weeks, one flag per milestone and a line for today that opens in view", async ({ page }) => {
  await openTimeline(page);
  const header = page.locator(".tl-header");
  await expect(header.locator(".tl-month").first()).toBeVisible();
  await expect(header.locator(".tl-week").first()).toBeVisible();
  await expect(header.locator(".tl-flag-text")).toHaveText(["Missed", "Cycle A", "Cycle B"]);
  const today = page.getByTestId("timeline-today");
  const box = await today.boundingBox();
  const scroller = await issues(page).boundingBox();
  expect(box && scroller && box.x > scroller.x && box.x < scroller.x + scroller.width).toBe(true);
  // A point left of today is before it, one right of it after.
  expect(await left(point(page, 6))).toBeLessThan(box?.x ?? 0);
  expect(await left(point(page, 1))).toBeGreaterThan(box?.x ?? 0);
  // Late and open: marked as overdue.
  await expect(point(page, 6)).toHaveClass(/overdue/);
  await expect(point(page, 1)).not.toHaveClass(/overdue/);
});

test("with dates far in the past the axis still opens on today, and zooming out keeps it in view", async ({ page }) => {
  const far = { ...SNAPSHOT, milestones: [...SNAPSHOT.milestones, milestoneView("kuxyy/pard", 5, "Long ago", iso(-120))], issues: [...SNAPSHOT.issues, plannedView(7, "From long ago", { status: ["Todo", "Planned"], milestone: [5, "Long ago"] }, { updated_at: "2026-12-03T12:00:00Z" })] };
  await openTimeline(page, far);
  const scroller = issues(page);
  const inView = async () => {
    const today = (await page.getByTestId("timeline-today").boundingBox())?.x ?? Number.NaN;
    const box = await scroller.boundingBox();
    return today > (box?.x ?? 0) && today < (box?.x ?? 0) + (box?.width ?? 0);
  };
  await expect.poll(inView).toBe(true);
  expect(await scroller.evaluate((el) => el.scrollLeft)).toBeGreaterThan(1000);
  await page.getByRole("button", { name: "Months", exact: true }).click();
  await expect.poll(inView).toBe(true);
});

test("an overdue date is worded on the dot's left, clear of the today line", async ({ page }) => {
  await openTimeline(page);
  const words = point(page, 6).locator(".tl-point-text");
  const dot = point(page, 6).locator(".tl-dot");
  const today = (await page.getByTestId("timeline-today").boundingBox())?.x ?? Number.NaN;
  const text = await words.boundingBox();
  const mark = await dot.boundingBox();
  expect((text?.x ?? 0) + (text?.width ?? 0)).toBeLessThanOrEqual((mark?.x ?? 0) + 1);
  expect((text?.x ?? 0) + (text?.width ?? 0)).toBeLessThan(today);
  // A date to come keeps its words on the right.
  const next = await point(page, 1).locator(".tl-point-text").boundingBox();
  expect(next?.x ?? 0).toBeGreaterThan((await point(page, 1).locator(".tl-dot").boundingBox())?.x ?? 0);
});

test("a milestone far ahead does not stretch the axis: its issue sits pinned at the end, with its own date", async ({ page }) => {
  const far = {
    ...SNAPSHOT,
    milestones: [...SNAPSHOT.milestones, milestoneView("kuxyy/pard", 5, "Someday far", "2099-06-01")],
    issues: [...SNAPSHOT.issues, plannedView(7, "Far ahead", { status: ["Todo", "Planned"], milestone: [5, "Someday far"] }, { updated_at: "2026-12-03T12:00:00Z" })],
  };
  await openTimeline(page, far);
  // Two years at 24 px a day, plus padding: far less than the ~73 years to 2099.
  const width = await page.locator(".tl-header").evaluate((el) => el.getBoundingClientRect().width);
  expect(width).toBeLessThan(800 * 24);
  await expect(point(page, 7)).toHaveClass(/beyond-after/);
  await expect(point(page, 7)).toHaveAttribute("data-day", "2099-06-01");
  await expect(page.locator(".tl-flag-text")).not.toContainText(["Someday far"]);
});

test("rows are grouped as the list, and the issues with no date are in a last group, No dates", async ({ page }) => {
  await openTimeline(page);
  await expect(groups(page)).toHaveText(["Todo", "In progress", "No dates"]);
  await expect(issues(page).locator(".group-row").last()).toContainText("2");
  const order = await issues(page).locator(".issue-row").evaluateAll((rows) => rows.map((r) => r.getAttribute("data-key")));
  expect(order.slice(-2)).toEqual(["kuxyy/pard#4", "kuxyy/pard#5"]);
  // No point for them: they have no date.
  await expect(row(page, 4).getByTestId("timeline-point")).toHaveCount(0);
  await expect(row(page, 5).getByTestId("timeline-point")).toHaveCount(0);
});

test("filters apply as in the list, and no No dates group shows when every issue shown has a date", async ({ page }) => {
  await openTimeline(page);
  await page.getByRole("searchbox", { name: "Filter by title" }).fill("sync");
  await expect(issues(page).locator(".issue-row")).toHaveCount(2);
  await expect(groups(page)).toHaveText(["Todo", "In progress"]);
  await expect(page.locator(".tl-header .tl-flag-text")).toHaveText(["Cycle A"]);
});

test("J and K move between issues, Enter opens one and Esc comes back to the same row", async ({ page }) => {
  await openTimeline(page);
  await expect(active(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
  await page.keyboard.press("j");
  await expect(active(page)).toHaveAttribute("data-key", "kuxyy/pard#2");
  await page.keyboard.press("j");
  await expect(active(page)).toHaveAttribute("data-key", "kuxyy/pard#3");
  await page.keyboard.press("k");
  await expect(active(page)).toHaveAttribute("data-key", "kuxyy/pard#2");
  await page.keyboard.press("Enter");
  await expect(page.locator(".issue-detail")).toBeVisible();
  await expect(page.locator(".issue-detail")).toHaveAttribute("aria-label", "Issue kuxyy/pard#2");
  await page.keyboard.press("Escape");
  await expect(page.locator(".issue-detail")).toHaveCount(0);
  await expect(issues(page)).toHaveClass(/timeline/);
  await expect(active(page)).toHaveAttribute("data-key", "kuxyy/pard#2");
});

test("the axis scrolls sideways while the title column and the header stay put", async ({ page }) => {
  await openTimeline(page);
  const scroller = issues(page);
  expect(await scroller.evaluate((el) => el.scrollWidth > el.clientWidth)).toBe(true);
  const title = row(page, 1).locator(".issue-title");
  const before = (await title.boundingBox())?.x ?? Number.NaN;
  const pointBefore = await left(point(page, 1));
  await scroller.evaluate((el) => (el.scrollLeft += 200));
  await expect.poll(async () => (await left(point(page, 1))) < pointBefore - 150).toBe(true);
  expect((await title.boundingBox())?.x ?? Number.NaN).toBeCloseTo(before, 0);
  const corner = (await page.locator(".tl-corner").boundingBox())?.x ?? Number.NaN;
  expect(corner).toBeCloseTo((await scroller.boundingBox())?.x ?? 0, 0);
  // Today brings the axis back to today.
  await page.getByRole("button", { name: "Today", exact: true }).first().click();
  const today = (await page.getByTestId("timeline-today").boundingBox())?.x ?? Number.NaN;
  const box = await scroller.boundingBox();
  expect(today).toBeGreaterThan(box?.x ?? 0);
  expect(today).toBeLessThan((box?.x ?? 0) + (box?.width ?? 0));
});

test("with nothing dated the timeline still has an axis around today and every issue under No dates", async ({ page }) => {
  await openTimeline(page, { ...SNAPSHOT, milestones: [] });
  await expect(groups(page)).toHaveText(["No dates"]);
  await expect(page.getByTestId("timeline-today")).toBeVisible();
  await expect(page.locator(".tl-header .tl-flag")).toHaveCount(0);
});

test("at 950 px the timeline fits the window and keeps its keys", async ({ page }) => {
  await page.setViewportSize({ width: 950, height: 1042 });
  await openTimeline(page);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  await expect(page.locator(".tl-corner")).toBeVisible();
  await page.keyboard.press("j");
  await expect(active(page)).toHaveAttribute("data-key", "kuxyy/pard#2");
});

for (const [name, size] of [["wide", { width: 1500, height: 900 }], ["950", { width: 950, height: 1042 }]] as const) {
  test(`picture: the timeline at ${name}`, async ({ page }) => {
    test.skip(process.env.E2E_SCREENSHOTS !== "1", "review pictures: set E2E_SCREENSHOTS=1");
    const dark = THEMES.find((t) => t.kind === "dark");
    await page.setViewportSize(size);
    await start(page, SNAPSHOT, dark?.name);
    await chooseView(page, "Timeline");
    await expect(issues(page)).toHaveClass(/timeline/);
    await page.keyboard.press("j");
    await page.screenshot({ path: test.info().outputPath(`view-timeline-${name}.png`) });
  });
}
