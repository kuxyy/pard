import { expect, test, type Locator, type Page } from "@playwright/test";
import { EMPTY_SNAPSHOT, issueView, mockIpc } from "./tauri-mock.ts";
import { openSelect, pickOption } from "./select.ts";
import { THEMES, rgb } from "./themes.ts";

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
