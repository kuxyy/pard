import { expect, test, type Page } from "@playwright/test";
import { EMPTY_SNAPSHOT, mockIpc, plannedView, PARD_PLANNING, tokenRgb } from "./tauri-mock.ts";

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };

const SNAPSHOT = {
  ...EMPTY_SNAPSHOT,
  issues: [
    plannedView(1, "Fix the sync loop", { status: ["In progress", "Started"], priority: "P0" }, { labels: [{ name: "bug", color: "d73a4a" }] }),
    plannedView(2, "Write the list docs", { status: ["Todo", "Planned"], priority: "P2" }),
    plannedView(3, "Sync status bar", { status: ["Todo", "Planned"], priority: "P1" }),
  ],
  planning: [PARD_PLANNING],
};

async function start(page: Page) {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"] },
    available_sources: { repos: [] },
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

/** Every icon in the sidebar: its visible <svg>s, excluding the brand mark and small disclosure chevrons. */
function sidebarIcons(page: Page) {
  return page.locator(".sidebar svg:visible").evaluateAll((svgs) =>
    svgs
      .filter((svg) => !svg.closest(".brand-mark") && !svg.classList.contains("sidebar-chevron") && !svg.parentElement?.closest("svg"))
      .map((svg) => {
        const box = svg.getBoundingClientRect();
        return { icon: svg.getAttribute("class") ?? svg.outerHTML.slice(0, 60), width: box.width, height: box.height };
      }),
  );
}

/** The first path of the drawings that are flat or small by design: `terminal` and `plus`. */
const FLAT_DRAWINGS = ["M4 5L10.5571", "M5 12H19"];

/**
 * The drawn ink of each sidebar icon, in CSS px: the largest side of its drawing's bounding box,
 * plus the stroke, at the scale the icon is shown. A wide, flat drawing (the terminal) counts by
 * its largest side.
 */
function sidebarInk(page: Page) {
  return page.locator(".sidebar svg:visible").evaluateAll((svgs) =>
    svgs
      .filter((svg) => !svg.closest(".brand-mark") && !svg.classList.contains("sidebar-chevron") && !svg.parentElement?.closest("svg"))
      .map((svg) => {
        const graphic = svg as unknown as SVGGraphicsElement;
        const box = graphic.getBBox();
        const view = (svg as unknown as SVGSVGElement).viewBox.baseVal;
        const scale = svg.getBoundingClientRect().width / view.width;
        const stroke = parseFloat(getComputedStyle(svg).strokeWidth) || 0;
        const first = svg.querySelector("path")?.getAttribute("d") ?? "";
        return { icon: svg.getAttribute("class") ?? svg.outerHTML.slice(0, 60), first, ink: (Math.max(box.width, box.height) + stroke) * scale };
      }),
  );
}

test("every icon in the sidebar has one size, the size of its text", async ({ page }) => {
  await start(page);
  const text = await page
    .locator(".sidebar")
    .getByRole("button", { name: "All issues" })
    .evaluate((item) => parseFloat(getComputedStyle(item).fontSize));

  const icons = await sidebarIcons(page);
  // The pages, the Projects (the Roadmap cube) and the footer's utilities.
  expect(icons.length).toBeGreaterThan(8);
  const size = icons[0]?.width ?? 0;
  // A 14 px box beside the 13 px text; the drawing inside is about as large as the text.
  expect(size, `icons ${size}px beside ${text}px text`).toBe(14);
  for (const box of icons) expect(box, box.icon).toMatchObject({ width: size, height: size });

  const inks = await sidebarInk(page);
  expect(inks.length).toBe(icons.length);
  for (const { icon, first, ink } of inks) {
    const note = `${icon} draws ${ink.toFixed(1)}px beside ${text}px text`;
    // Keyline draws a pull request or a workflow 11.7 px, a circle 12.8 px: about the text.
    // A flat drawing is shorter by its largest side: the terminal's prompt and the plus of the
    // Projects heading (a small control, not a page icon) are 9 to 11 px.
    const flat = FLAT_DRAWINGS.some((start) => first.startsWith(start));
    expect(ink, note).toBeGreaterThanOrEqual(flat ? 9 : 11);
    expect(ink, note).toBeLessThanOrEqual(13.5);
  }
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

test("a selected row rests dimmer, lights up quickly under the pointer and dims back slowly", async ({ page }) => {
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
  // It lights up quickly and dims slowly: the rise is shorter than the fall.
  expect(hovered.property).toContain("background-color");
  expect(parseFloat(hovered.duration)).toBeGreaterThan(0);
  expect(parseFloat(hovered.duration)).toBeLessThan(parseFloat(resting.duration));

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
