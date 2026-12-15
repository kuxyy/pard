// Scrollbars (docs/design.md › Scrollbars). Computed style says nothing about the
// `::-webkit-scrollbar*` parts, so these read the pixels Chromium paints and compare them with the
// theme's tokens. Screenshots with E2E_SCREENSHOTS=1.
import { expect, test, type Locator, type Page } from "@playwright/test";
import { EMPTY_SNAPSHOT, manySnapshot, mockIpc, snap } from "./tauri-mock.ts";
import ayuDark from "../src/themes/ayu-dark.json" with { type: "json" };
import ayuLight from "../src/themes/ayu-light.json" with { type: "json" };
import gruvboxDark from "../src/themes/gruvbox-dark.json" with { type: "json" };

// Headless Chromium hides scrollbars unless told not to.
test.use({ launchOptions: { ignoreDefaultArgs: ["--hide-scrollbars"] } });

/** The scrollbar's thickness, which is also each arrow button's length. */
const SIZE = 14;

async function start(page: Page, theme: string) {
  await mockIpc(page, {
    app_info: { name: "pard", header: "less noise. more progress.", version: "0.1.0" },
    auth_state: true,
    appearance: { theme, ui_font: null, mono_font: null, themes: [] },
    sources: { repos: ["kuxyy/pard"], projects: [{ id: "PVT_roadmap", title: "Roadmap" }] },
    snapshot: manySnapshot(40),
    fetch: EMPTY_SNAPSHOT,
  });
  await page.goto("/");
  await expect(page.locator(".issue-row.active")).toBeVisible();
}

async function scrollToMiddle(list: Locator) {
  await list.evaluate((el) => {
    el.scrollTop = (el.scrollHeight - el.clientHeight) / 2;
    el.scrollLeft = (el.scrollWidth - el.clientWidth) / 2;
  });
}

/**
 * The scrollbar along `list`'s right or bottom edge, as `#RRGGBB` pixels indexed by
 * [along the bar][across it], so both directions read the same way.
 */
async function scrollbarPixels(page: Page, list: Locator, axis: "vertical" | "horizontal") {
  const box = await list.boundingBox();
  if (box === null) throw new Error("the scrolling element is not shown");
  const vertical = axis === "vertical";
  const clip = vertical
    ? { x: box.x + box.width - SIZE, y: box.y, width: SIZE, height: box.height }
    : { x: box.x, y: box.y + box.height - SIZE, width: box.width, height: SIZE };
  const png = (await page.screenshot({ clip, scale: "css" })).toString("base64");
  return page.evaluate(
    async ({ png, vertical }) => {
      const image = new Image();
      image.src = `data:image/png;base64,${png}`;
      await image.decode();
      const canvas = document.createElement("canvas");
      canvas.width = image.width;
      canvas.height = image.height;
      const context = canvas.getContext("2d");
      if (context === null) throw new Error("no 2d context");
      context.drawImage(image, 0, 0);
      const hex = (x: number, y: number) =>
        `#${[...context.getImageData(x, y, 1, 1).data.slice(0, 3)]
          .map((v) => v.toString(16).padStart(2, "0"))
          .join("")}`.toUpperCase();
      const length = vertical ? image.height : image.width;
      const thickness = vertical ? image.width : image.height;
      return Array.from({ length }, (_, along) =>
        Array.from({ length: thickness }, (_, across) => (vertical ? hex(across, along) : hex(along, across))),
      );
    },
    { png, vertical },
  );
}

/** The colors of the two arrow squares and the rows of the thumb between them. */
function parts(pixels: string[][], background: string) {
  const between = pixels.slice(SIZE, -SIZE);
  const thumbRows = between.flatMap((row, i) => (row[SIZE / 2] === background ? [] : [i + SIZE]));
  return {
    start: new Set(pixels.slice(0, SIZE).flat()),
    end: new Set(pixels.slice(-SIZE).flat()),
    thumbRows,
    between,
  };
}

/** Points the mouse at `along` pixels from the start of the bar, in the middle of its thickness. */
async function pointAt(page: Page, list: Locator, axis: "vertical" | "horizontal", along: number) {
  const box = await list.boundingBox();
  if (box === null) throw new Error("the scrolling element is not shown");
  if (axis === "vertical") await page.mouse.move(box.x + box.width - SIZE / 2, box.y + along);
  else await page.mouse.move(box.x + along, box.y + box.height - SIZE / 2);
}

async function expectThemedScrollbar(
  page: Page,
  list: Locator,
  axis: "vertical" | "horizontal",
  colors: Record<string, string>,
  /** The token painted behind the bar. */
  behind: string,
) {
  const token = (name: string) => (colors[name] ?? "").toUpperCase();
  const background = token(behind);
  const read = async () => parts(await scrollbarPixels(page, list, axis), background);

  await page.mouse.move(0, 0);
  const idle = await read();
  // One arrow at each end, in text/secondary, on no button background.
  for (const end of [idle.start, idle.end]) {
    expect(end).toContain(token("text/secondary"));
    expect(end).toContain(background);
    expect(end).not.toContain(token("border/strong"));
  }
  // A thumb in border/strong, at least 8 px wide, see-through on both sides of it.
  const middle = idle.thumbRows[Math.floor(idle.thumbRows.length / 2)] ?? 0;
  const across = idle.between[middle - SIZE] ?? [];
  expect(across.filter((c) => c === token("border/strong")).length).toBeGreaterThanOrEqual(8);
  expect([across[0], across[SIZE - 1]]).toEqual([background, background]);
  // No track: apart from the thumb, one unbroken run, everything between the arrows is the window.
  expect(idle.thumbRows.length).toBe((idle.thumbRows.at(-1) ?? 0) - (idle.thumbRows[0] ?? 0) + 1);
  const track = idle.between.filter((_, i) => !idle.thumbRows.includes(i + SIZE));
  expect(track.length).toBeGreaterThan(0);
  expect(new Set(track.flat())).toEqual(new Set([background]));
  // No second arrow next to either one.
  expect(idle.thumbRows[0]).toBeGreaterThan(SIZE);

  await pointAt(page, list, axis, middle);
  await expect.poll(async () => [...new Set((await read()).between.flat())]).toContain(token("text/muted"));

  const length = idle.between.length + 2 * SIZE;
  await pointAt(page, list, axis, SIZE / 2);
  await expect.poll(async () => [...(await read()).start]).toContain(token("text/primary"));
  await pointAt(page, list, axis, length - SIZE / 2);
  await expect.poll(async () => [...(await read()).end]).toContain(token("text/primary"));
  await page.mouse.move(0, 0);
}

for (const theme of [ayuDark, ayuLight, gruvboxDark]) {
  const slug = theme.name.toLowerCase().replaceAll(" ", "-");

  test(`the issue list's scrollbar takes its colors from ${theme.name}`, async ({ page }) => {
    await start(page, theme.name);
    const list = page.locator(".issue-scroller");
    await scrollToMiddle(list);
    // The standard properties would switch the pseudo-element rules off.
    expect(await list.evaluate((el) => getComputedStyle(el).scrollbarColor)).toBe("auto");
    expect(await list.evaluate((el: HTMLElement) => el.offsetWidth - el.clientWidth)).toBe(SIZE);
    // The list sits on the content card.
    await expectThemedScrollbar(page, list, "vertical", theme.colors, "bg/panel");
    await snap(page, `test-results/scrollbars-${slug}.png`);
  });
}

test("a sideways scrollbar has one arrow at each end too", async ({ page }) => {
  await start(page, ayuDark.name);
  await page.evaluate(() => {
    const box = document.createElement("div");
    box.id = "sideways";
    box.style.cssText = "position:fixed;top:0;left:0;width:300px;height:60px;overflow:auto;background:var(--bg-app);z-index:99";
    const wide = document.createElement("div");
    wide.style.cssText = "width:900px;height:20px";
    box.append(wide);
    document.body.append(box);
  });
  const box = page.locator("#sideways");
  await scrollToMiddle(box);
  await expectThemedScrollbar(page, box, "horizontal", ayuDark.colors, "bg/app");
});

// Zoomed crops for the review: a short window keeps both arrows and the thumb in one picture.
test.describe("close up", () => {
  test.use({ viewport: { width: 1000, height: 420 }, deviceScaleFactor: 4 });

  for (const theme of [ayuDark, ayuLight, gruvboxDark]) {
    const slug = theme.name.toLowerCase().replaceAll(" ", "-");

    test(`${theme.name} close up`, async ({ page }) => {
      test.skip(process.env.E2E_SCREENSHOTS !== "1", "only captures a review screenshot");
      await start(page, theme.name);
      const list = page.locator(".issue-scroller");
      await scrollToMiddle(list);
      const box = await list.boundingBox();
      if (box === null) throw new Error("the list is not shown");
      await page.screenshot({
        path: `test-results/scrollbars-${slug}-zoom.png`,
        clip: { x: box.x + box.width - 160, y: box.y, width: 160, height: box.height },
      });
    });
  }
});
