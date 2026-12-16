import { expect, test, type Page } from "@playwright/test";
import { EMPTY_SNAPSHOT, issueView, itemView, mockIpc, ROADMAP, tokenRgb } from "./tauri-mock.ts";

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };

const SNAPSHOT = {
  issues: [
    { ...issueView(1, "Fix the sync loop"), labels: [{ name: "bug", color: "d73a4a" }] },
    issueView(2, "Write the list docs"),
    issueView(3, "Sync status bar"),
  ],
  project_items: [
    itemView(1, "PVT_roadmap", { Status: "In progress", Priority: "P0" }),
    itemView(2, "PVT_roadmap", { Status: "Todo", Priority: "P2" }),
    itemView(3, "PVT_roadmap", { Status: "Todo", Priority: "P1" }),
  ],
  projects: [ROADMAP],
};

async function start(page: Page) {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"], projects: [{ id: "PVT_roadmap", title: "Roadmap" }] },
    available_sources: { repos: [], projects: [] },
    set_sources: null,
    sign_out: null,
    snapshot: SNAPSHOT,
    fetch: EMPTY_SNAPSHOT,
  });
  await page.goto("/");
  await expect(issues(page)).toBeVisible();
}

const issues = (page: Page) => page.getByRole("listbox", { name: "Issues" });
const active = (page: Page) => issues(page).locator('[role="option"][aria-selected="true"]');

/** Every icon drawn on the page: visible <svg>s, but the empty-state drawing and the brand mark. */
function iconBoxes(page: Page) {
  return page.locator("svg:visible").evaluateAll((svgs) =>
    svgs
      .filter((svg) => !svg.closest(".empty-drawing, .brand-mark") && !svg.parentElement?.closest("svg"))
      .map((svg) => {
        const box = svg.getBoundingClientRect();
        return { icon: svg.getAttribute("class") ?? svg.outerHTML.slice(0, 60), width: box.width, height: box.height };
      }),
  );
}

async function iconSize(page: Page): Promise<number> {
  return page.evaluate(() => parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--size-icon")));
}

test("every icon in the shell, the list and the detail is drawn at --size-icon", async ({ page }) => {
  await start(page);
  const size = await iconSize(page);
  expect(size).toBe(16);

  const inList = await iconBoxes(page);
  expect(inList.length).toBeGreaterThan(5);
  for (const box of inList) expect(box, box.icon).toMatchObject({ width: size, height: size });

  await active(page).press("Enter");
  await expect(page.getByRole("heading", { name: "Fix the sync loop" })).toBeVisible();
  const inDetail = await iconBoxes(page);
  for (const box of inDetail) expect(box, box.icon).toMatchObject({ width: size, height: size });
});

/** The highlight a row draws behind itself, and how it moves. */
function highlight(page: Page) {
  return active(page).evaluate((row) => {
    const style = getComputedStyle(row, "::before");
    return {
      background: style.backgroundColor,
      property: style.transitionProperty,
      duration: style.transitionDuration,
      easing: style.transitionTimingFunction,
    };
  });
}

test("a selected row rests dimmer, lights up under the pointer and dims back along the same curve", async ({ page }) => {
  await start(page);
  const rest = await tokenRgb(page, "--bg-selected-rest");
  const lit = await tokenRgb(page, "--bg-selected");
  expect(rest).not.toBe(lit);

  await page.mouse.move(0, 0);
  await expect.poll(async () => (await highlight(page)).background).toBe(rest);
  const resting = await highlight(page);
  expect(resting.property).toContain("background-color");
  expect(parseFloat(resting.duration)).toBeGreaterThanOrEqual(0.2);

  await active(page).hover();
  await expect.poll(async () => (await highlight(page)).background).toBe(lit);
  const hovered = await highlight(page);
  // One transition for both ways: it rises and falls over the same time and curve.
  expect({ duration: hovered.duration, easing: hovered.easing }).toEqual({
    duration: resting.duration,
    easing: resting.easing,
  });

  await page.mouse.move(0, 0);
  // Gradual: just after the pointer leaves it is still on its way down.
  expect((await highlight(page)).background).not.toBe(rest);
  await expect.poll(async () => (await highlight(page)).background).toBe(rest);
});

test("with reduced motion the selection lights and dims at once", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await start(page);
  expect(parseFloat((await highlight(page)).duration)).toBe(0);
});
