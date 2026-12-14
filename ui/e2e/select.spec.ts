import { expect, test, type Locator, type Page } from "@playwright/test";
import { EMPTY_SNAPSHOT, issueView, mockIpc } from "./tauri-mock.ts";
import { settled } from "./motion.ts";
import { openSelect, pickOption } from "./select.ts";
import { THEMES, rgb } from "./themes.ts";

const ayu = THEMES[0] as (typeof THEMES)[number];

// <Select> (docs/design.md › Select): the themed drop-down, on the issue list's filters.

const LABELS = Array.from({ length: 12 }, (_, i) => `area-${String(i + 1).padStart(2, "0")}`);

async function start(page: Page, answers: Record<string, unknown> = {}) {
  const labelled = { ...issueView(1, "Labelled"), labels: LABELS.map((name) => ({ name, color: "888888" })) };
  await mockIpc(page, {
    app_info: { name: "pard", header: "less noise. more progress.", version: "0.1.0" },
    auth_state: true,
    sources: { repos: ["kuxyy/pard"], projects: [] },
    snapshot: { ...EMPTY_SNAPSHOT, issues: [labelled, issueView(2, "Plain")] },
    ...answers,
  });
  await page.goto("/");
  await expect(page.locator(".issue-row.active")).toBeVisible();
}

const labelFilter = (page: Page) => page.getByRole("combobox", { name: "Filter by label" });
const menu = (page: Page) => page.getByRole("listbox", { name: "Filter by label" });
const active = (page: Page) => menu(page).locator(".select-option.active");
const rows = (page: Page) => page.locator(".issue-row");

async function box(target: Locator) {
  const found = await target.boundingBox();
  if (found === null) throw new Error("not on screen");
  return found;
}

for (const key of ["Enter", "Space", "ArrowDown", "ArrowUp"]) {
  test(`${key} opens the list on the chosen option, with the focus on the trigger`, async ({ page }) => {
    await start(page);
    await labelFilter(page).focus();
    await page.keyboard.press(key);
    await expect(menu(page)).toBeVisible();
    await expect(labelFilter(page)).toBeFocused();
    await expect(active(page)).toHaveText("Any label");
    await expect(menu(page).getByRole("option", { selected: true })).toHaveText("Any label");
  });
}

test("arrows wrap, Enter and Space pick, and a long list scrolls to the active option", async ({ page }) => {
  await start(page);
  await labelFilter(page).focus();
  await page.keyboard.press("Enter");
  await page.keyboard.press("ArrowUp");
  await expect(active(page)).toHaveText("area-12");
  await expect(active(page)).toBeInViewport();
  // Eight 32 px options at most.
  expect((await box(menu(page))).height).toBeLessThanOrEqual(265);
  await page.keyboard.press("ArrowDown");
  await expect(active(page)).toHaveText("Any label");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");

  await expect(menu(page)).toHaveCount(0);
  await expect(labelFilter(page)).toBeFocused();
  await expect(labelFilter(page)).toHaveText("area-01");
  await expect(labelFilter(page)).toHaveAttribute("data-value", "area-01");
  await expect(rows(page)).toHaveCount(1);

  await page.keyboard.press("Space");
  await expect(active(page)).toHaveText("area-01");
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("Space");
  // The key's release does not open it again.
  await expect(menu(page)).toHaveCount(0);
  await expect(rows(page)).toHaveCount(2);
});

test("Escape, Tab and a press outside close without changing the value", async ({ page }) => {
  await start(page);
  await labelFilter(page).focus();
  await page.keyboard.press("Enter");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Escape");
  await expect(menu(page)).toHaveCount(0);
  await expect(labelFilter(page)).toBeFocused();
  await expect(labelFilter(page)).toHaveText("Any label");

  await page.keyboard.press("Enter");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Tab");
  await expect(menu(page)).toHaveCount(0);
  await expect(page.getByRole("combobox", { name: "Filter by priority" })).toBeFocused();
  await expect(labelFilter(page)).toHaveText("Any label");

  await openSelect(labelFilter(page));
  await page.mouse.click(1100, 700);
  await expect(menu(page)).toHaveCount(0);
  await expect(rows(page)).toHaveCount(2);
});

test("the focused trigger keeps the list's and the G shortcuts from acting", async ({ page }) => {
  await start(page);
  await pickOption(labelFilter(page), "Any label");
  await expect(labelFilter(page)).toBeFocused();
  const current = await page.locator(".issue-row.active").getAttribute("data-key");
  await page.keyboard.press("j");
  await page.keyboard.type("gb");
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeVisible();
  await expect(page.locator(".issue-row.active")).toHaveAttribute("data-key", current ?? "");
  // Esc on the closed trigger gives the keys back to the list.
  await page.keyboard.press("Escape");
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeFocused();
});

test("without room below, the list opens above the trigger and inside the window", async ({ page }) => {
  await page.setViewportSize({ width: 1200, height: 260 });
  await start(page);
  const trigger = await box(labelFilter(page));
  await openSelect(labelFilter(page));
  const list = await box(menu(page));
  expect(list.y).toBeGreaterThanOrEqual(8);
  expect(list.width).toBeGreaterThanOrEqual(trigger.width);
  // 260 px of window leave no room for 265 px on either side: it stops at the top margin.
  expect(list.y).toBe(8);
});

for (const theme of THEMES) {
  test(`the list takes its colors from the tokens of ${theme.name}`, async ({ page }) => {
    await start(page, { appearance: { theme: theme.name, ui_font: null, mono_font: null, themes: [] } });
    await openSelect(labelFilter(page));
    await expect(menu(page)).toHaveCSS("background-color", rgb(theme.colors["bg/elevated"]));
    await expect(menu(page)).toHaveCSS("border-top-color", rgb(theme.colors["border/strong"]));
    await expect(menu(page)).toHaveCSS("color", rgb(theme.colors["text/primary"]));
    await expect(menu(page)).not.toHaveCSS("box-shadow", "none");
    await expect(active(page)).toHaveCSS("background-color", rgb(theme.colors["bg/hover"]));
    await expect(labelFilter(page)).toHaveCSS("border-top-color", rgb(theme.colors.accent));
  });
}

test("in a dialog, Esc closes only the list, and a font menu lists its groups", async ({ page }) => {
  await start(page, { system_fonts: ["Consolas", "Verdana"] });
  await page.getByRole("button", { name: "Appearance", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Appearance", exact: true });
  const font = dialog.getByLabel("UI font", { exact: true });

  const list = await openSelect(font);
  await expect(list.getByRole("group", { name: "Bundled" }).getByRole("option")).toHaveText(["Inter (bundled default)", "Geist"]);
  await expect(list.getByRole("group", { name: "Installed system fonts" }).getByRole("option")).toHaveText(["Consolas", "Verdana"]);
  await page.keyboard.press("Escape");
  await expect(list).toHaveCount(0);
  await expect(dialog).toBeVisible();
  await expect(font).toBeFocused();

  // Geist is still a choice now that Inter is the default, and is listed once, as bundled.
  await pickOption(font, "Geist");
  await expect(page.locator("body")).toHaveCSS("font-family", /^"Geist Variable", "Inter Variable"/);
  await expect((await openSelect(font)).getByRole("option", { name: /Geist/ })).toHaveText(["Geist"]);
  await page.keyboard.press("Escape");

  // A press on an option, though the list is outside the dialog, is not a press outside it.
  await pickOption(font, "Verdana");
  await expect(dialog).toBeVisible();
  await expect(font).toHaveText("Verdana");
});

test("in the new-issue form, the keys an open list takes never reach the form", async ({ page }) => {
  await start(page);
  await page.keyboard.press("c");
  const form = page.getByRole("dialog", { name: "New issue" });
  await form.getByRole("textbox", { name: "Title" }).fill("Typed");
  const repo = form.getByRole("combobox", { name: "Repository" });
  const list = await openSelect(repo);
  await page.keyboard.press("Escape");
  await expect(list).toHaveCount(0);
  await expect(page.getByRole("alertdialog")).toHaveCount(0);
  await expect(repo).toBeFocused();
});

/**
 * Records the transitions each select list starts, one frame after it appears and one frame after
 * it is told to close: read from the page, so nothing races the 140–270 ms motion.
 */
async function recordListMotion(page: Page) {
  await page.evaluate(() => {
    const log: string[] = [];
    Object.assign(window, { listMotion: log });
    const record = (list: Element) => {
      const state = list.getAttribute("data-state");
      requestAnimationFrame(() => {
        for (const motion of list.getAnimations()) {
          const property = (motion as CSSTransition).transitionProperty;
          const frames = (motion.effect as KeyframeEffect).getKeyframes();
          log.push(`${state} ${property} ${String(frames[0]?.[property])} to ${String(frames.at(-1)?.[property])}`);
        }
      });
    };
    new MutationObserver((changes) => {
      for (const change of changes) {
        const nodes = change.type === "childList" ? change.addedNodes : [change.target];
        for (const node of nodes) if (node instanceof Element && node.matches(".select-menu")) record(node);
      }
    }).observe(document.body, { subtree: true, childList: true, attributeFilter: ["data-state"] });
  });
}

const listMotion = (page: Page) => page.evaluate(() => (window as unknown as { listMotion: string[] }).listMotion.sort());

test("the list enters and leaves with the surface motion", async ({ page }) => {
  await start(page);
  await recordListMotion(page);
  await labelFilter(page).focus();
  await page.keyboard.press("Enter");
  await expect.poll(() => listMotion(page)).toEqual(["open opacity 0 to 1", "open scale 0.98 to none"]);
  await expect(menu(page)).toHaveCSS("transform-origin", "0px 0px");
  await expect(menu(page)).toHaveCSS("border-radius", "12px");

  await settled(menu(page));
  await page.keyboard.press("Escape");
  // Where each starts is wherever the list was; where it ends is the recipe.
  await expect
    .poll(async () => (await listMotion(page)).filter((m) => m.startsWith("closed")).map((m) => m.replace(/ \S+ to /, " to ")))
    .toEqual(["closed opacity to 0", "closed scale to 0.98"]);
  // Gone from the DOM once the exit ended.
  await expect(page.locator(".select-menu")).toHaveCount(0);
});

test("with reduced motion the list comes and goes at once", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await start(page);
  await recordListMotion(page);
  await labelFilter(page).focus();
  await page.keyboard.press("Enter");
  await expect(menu(page)).toHaveCSS("transition-duration", "0s");
  await expect(menu(page)).toHaveCSS("opacity", "1");
  await expect(menu(page)).toHaveCSS("scale", "none");
  await page.keyboard.press("Escape");
  await expect(page.locator(".select-menu")).toHaveCount(0);
  expect(await listMotion(page)).toEqual([]);
});

test("a focused control has one ring: 1 px of accent, on the edge", async ({ page }) => {
  await start(page);
  // A control with no rule of its own, reached by keyboard.
  await page.evaluate(() => {
    const probe = document.createElement("button");
    probe.id = "ring-probe";
    probe.textContent = "probe";
    document.body.prepend(probe);
  });
  await page.keyboard.press("Shift");
  const probe = page.locator("#ring-probe");
  await probe.focus();
  await expect(probe).toHaveCSS("outline", `1px solid ${rgb(ayu.colors.accent)}`);
  await expect(probe).toHaveCSS("outline-offset", "0px");
});

/** What each shared recipe of base.css resolves to on a bare element, open or closed. */
function recipes(page: Page) {
  return page.evaluate(() => {
    const read = (className: string, state: string) => {
      const probe = document.createElement("div");
      probe.className = className;
      probe.dataset.state = state;
      document.body.append(probe);
      // Past its own enter transition, if it has one: the resting values.
      for (const motion of probe.getAnimations()) motion.finish();
      const style = getComputedStyle(probe);
      const found = {
        transition: `${style.transitionProperty} / ${style.transitionDuration}`,
        opacity: style.opacity,
        scale: style.scale,
        rows: style.gridTemplateRows,
      };
      probe.remove();
      return found;
    };
    return {
      palette: read("surface palette", "closed"),
      dialog: read("dialog", "closed"),
      openScrim: read("scrim", "open"),
      closedScrim: read("scrim", "closed"),
      collapse: read("collapse", "closed"),
      hover: read("hoverable", "open"),
    };
  });
}

test("the shared recipes move as measured, and not at all with reduced motion", async ({ page }) => {
  await start(page);
  const moving = await recipes(page);
  expect(moving.palette).toMatchObject({ scale: "0.96", opacity: "0" });
  expect(moving.dialog).toMatchObject({ transition: "opacity, scale / 0.3s, 0.3s", scale: "0.95", opacity: "0" });
  expect(moving.openScrim).toMatchObject({ transition: "opacity / 0.4s", opacity: "0.6" });
  expect(moving.closedScrim).toMatchObject({ transition: "opacity / 0.28s", opacity: "0" });
  expect(moving.collapse).toMatchObject({ transition: "grid-template-rows / 0.19s", rows: "0px" });
  expect(moving.hover.transition).toBe("background-color / 0.15s");

  await page.emulateMedia({ reducedMotion: "reduce" });
  const still = await recipes(page);
  for (const [name, found] of Object.entries(still)) expect(found.transition, name).toBe("all / 0s");
  expect(still.dialog).toMatchObject({ scale: "none", opacity: "0" });
});
