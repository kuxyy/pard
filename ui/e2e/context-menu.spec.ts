import { expect, test, type Page } from "@playwright/test";
import { calls, EMPTY_SNAPSHOT, milestoneView, mockIpc, PARD_PLANNING, plannedView, snap, tokenRgb } from "./tauri-mock.ts";
import { recordMotion, recordedExits, settled } from "./motion.ts";
import { chooseView } from "./select.ts";

// The context menu of an issue row, in the list and on the board (docs/design.md › Context menu):
// a right click, Shift+F10 or the menu key, then the keys of a menu.

const SNAPSHOT = {
  ...EMPTY_SNAPSHOT,
  issues: [
    plannedView(1, "Fix the sync loop", { status: ["Todo", "Planned"], priority: "P1" }, { updated_at: "2026-12-08T12:00:00Z" }),
    plannedView(2, "Write the list docs", { status: ["Todo", "Planned"] }, { updated_at: "2026-12-07T00:00:00Z" }),
    plannedView(3, "Third issue", {}, { updated_at: "2026-12-06T00:00:00Z" }),
  ],
  planning: [PARD_PLANNING],
  milestones: [milestoneView("kuxyy/pard", 1, "v1", "2999-01-01")],
};

async function open(page: Page, snapshot: object = SNAPSHOT) {
  await mockIpc(page, {
    app_info: { name: "pard", header: "less noise. more progress.", version: "0.1.0" },
    auth_state: true,
    sources: { repos: ["kuxyy/pard", "acme/web"] },
    available_sources: { repos: [] },
    set_sources: null,
    sign_out: null,
    snapshot,
    fetch: EMPTY_SNAPSHOT,
  });
  await page.goto("/");
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
  await expect(issues(page)).toBeFocused();
}

const issues = (page: Page) => page.getByRole("listbox", { name: "Issues" });
const selected = (page: Page) => issues(page).locator('[role="option"][aria-selected="true"]');
const row = (page: Page, n: number) => issues(page).locator(`[data-key="kuxyy/pard#${n}"]`);
const menus = (page: Page) => page.getByRole("menu");
const menu = (page: Page, name = "kuxyy/pard#1") => page.getByRole("menu", { name, exact: true });
const item = (page: Page, name: string) => page.getByRole("menuitem", { name, exact: true });
const active = (page: Page) => page.locator(".context-menu-item.active");

const statusWrite = (issueIds: string[], name: string) => ({
  cmd: "set_issue_planning",
  args: { issueIds, change: { kind: "Status", name } },
});


test("a right click opens the menu at the pointer, and Esc gives the focus back to the row", async ({ page }) => {
  await open(page);
  const box = await row(page, 2).boundingBox();
  if (!box) throw new Error("no row");
  await page.mouse.click(box.x + 120, box.y + 10, { button: "right" });

  const list = menu(page, "kuxyy/pard#2");
  await expect(list).toBeFocused();
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#2");
  await expect(list.getByRole("menuitem")).toHaveText([/Status/, /Priority/, /Estimate/, /Milestone/, "Open on GitHub", "Copy link", "Copy number", /Delete issue/]);
  // The shortcuts are drawn as key chips; nothing is highlighted until the pointer or a key moves.
  await expect(item(page, "Status").locator("kbd")).toHaveText("S");
  await expect(item(page, "Priority").locator("kbd")).toHaveText("P");
  // The one key chip of the app (src/shortcuts/Keys.css): an outlined 17 px box in the UI font.
  const chip = item(page, "Status").locator("kbd");
  await expect(chip).toHaveCSS("height", "17px");
  await expect(chip).toHaveCSS("min-width", "17px");
  await expect(chip).toHaveCSS("border-top-width", "1px");
  await expect(chip).toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
  expect(await chip.evaluate((el) => getComputedStyle(el).color)).toBe(await tokenRgb(page, "--text-muted"));
  await expect(active(page)).toHaveCount(0);
  await expect(list.getByRole("separator")).toHaveCount(2);
  await settled(list);
  const placed = await list.boundingBox();
  expect(placed?.x).toBe(box.x + 120);
  expect(placed?.y).toBe(box.y + 10);
  expect(placed?.width).toBe(190);
  expect((await item(page, "Copy link").boundingBox())?.height).toBe(32);

  await item(page, "Copy link").hover();
  await expect(active(page)).toHaveText("Copy link");
  const highlight = await active(page).evaluate((el) => getComputedStyle(el, "::before").backgroundColor);
  expect(highlight).toBe(await tokenRgb(page, "--bg-hover-menu"));
  await snap(page, "test-results/context-menu.png");

  await page.keyboard.press("Escape");
  await expect(menus(page)).toHaveCount(0);
  await expect(issues(page)).toBeFocused();
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#2");
});

test("near the window's corner the menu opens inward, growing from that corner", async ({ page }) => {
  await open(page);
  const view = page.viewportSize();
  if (!view) throw new Error("no viewport");
  // No row reaches the corner: the event carries the pointer's place as a real one does.
  await row(page, 1).evaluate(
    (el, at) => el.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, ...at })),
    { clientX: view.width - 2, clientY: view.height - 2 },
  );
  const list = menu(page);
  await settled(list);
  const box = await list.boundingBox();
  if (!box) throw new Error("no menu");
  expect(box.x + box.width).toBeLessThanOrEqual(view.width - 8);
  expect(box.y + box.height).toBeLessThanOrEqual(view.height - 8);
  expect(await list.evaluate((el) => el.style.getPropertyValue("--surface-origin"))).toBe("right bottom");
});

test("Shift+F10 opens it under the row, and a status picked by keyboard writes what S writes", async ({ page }) => {
  await open(page);
  await page.keyboard.press("Shift+F10");
  await expect(menu(page)).toBeFocused();
  await expect(active(page)).toHaveText(/Status/);

  await page.keyboard.press("ArrowDown");
  await expect(active(page)).toHaveText(/Priority/);
  await page.keyboard.press("End");
  await expect(active(page)).toHaveText(/Delete issue/);
  await page.keyboard.press("ArrowDown");
  await expect(active(page)).toHaveText(/Status/);
  await page.keyboard.press("ArrowUp");
  await expect(active(page)).toHaveText(/Delete issue/);
  await page.keyboard.press("Home");

  // → opens the submenu on the current value; ← and Esc leave it for its parent.
  const submenu = page.getByRole("menu", { name: "Status", exact: true });
  await page.keyboard.press("ArrowRight");
  await expect(submenu).toBeFocused();
  await expect(submenu.getByRole("menuitem")).toHaveText(["Backlog", "Todo", "In progress", "Done", "Not planned"]);
  await expect(submenu.locator(".context-menu-item.active")).toHaveText("Todo");
  await expect(submenu.getByRole("menuitem", { name: "Todo, current value" }).locator(".menu-check")).toBeVisible();
  await snap(page, "test-results/context-menu-submenu.png");
  await page.keyboard.press("ArrowLeft");
  await expect(submenu).toHaveCount(0);
  await expect(menu(page)).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(submenu).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(submenu).toHaveCount(0);
  await expect(menu(page)).toBeFocused();

  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(menus(page)).toHaveCount(0);
  await expect(issues(page)).toBeFocused();
  await expect(selected(page)).toHaveAttribute("aria-description", "Done. Saving to GitHub…");
  expect(await calls(page, "set_issue_planning")).toEqual([statusWrite(["I_1"], "Done")]);
});

test("the menu key opens it, a hint's key opens its submenu and the list's keys stay quiet", async ({ page }) => {
  await open(page);
  await page.keyboard.press("ContextMenu");
  await expect(menu(page)).toBeFocused();
  // J would move the focused row if the list still had the keys.
  await page.keyboard.press("j");
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
  await page.keyboard.press("p");
  await expect(page.getByRole("menu", { name: "Priority", exact: true })).toBeFocused();
  await expect(page.locator(".field-menu")).toHaveCount(0);
  await page.keyboard.press("Tab");
  await expect(menus(page)).toHaveCount(0);
  await expect(issues(page)).toBeFocused();
});

test("the pointer opens a submenu, a click picks, and a press outside closes with nothing done", async ({ page }) => {
  await open(page);
  await row(page, 1).click({ button: "right" });
  await item(page, "Status").hover();
  const submenu = page.getByRole("menu", { name: "Status", exact: true });
  await expect(submenu).toBeVisible();
  await page.locator(".filter-count").click();
  await expect(menus(page)).toHaveCount(0);
  expect(await calls(page, "set_issue_planning")).toEqual([]);

  await row(page, 1).click({ button: "right" });
  await item(page, "Status").hover();
  await submenu.getByRole("menuitem", { name: "Backlog" }).click();
  await expect(menus(page)).toHaveCount(0);
  expect(await calls(page, "set_issue_planning")).toEqual([statusWrite(["I_1"], "Backlog")]);
});

test("Copy link, Copy number and Open on GitHub ask the app for the issue's page", async ({ page }) => {
  await open(page);
  for (const label of ["Copy link", "Copy number", "Open on GitHub"]) {
    await row(page, 1).click({ button: "right" });
    await item(page, label).click();
    await expect(menus(page)).toHaveCount(0);
  }
  const url = "https://github.com/kuxyy/pard/issues/1";
  expect((await calls(page, "copy_text")).map((c) => c.args)).toEqual([{ text: url }, { text: "#1" }]);
  expect((await calls(page, "open_on_github")).map((c) => c.args)).toEqual([{ url }]);
});

test("Status of an issue whose repository has no options yet says so, from the menu as from the key", async ({ page }) => {
  // A repository GitHub's options have not been read for yet.
  const web = { ...plannedView(3, "Not read yet", {}, { updated_at: "2026-12-06T00:00:00Z" }), repo: "acme/web", node_id: "I_w3" };
  await open(page, { ...SNAPSHOT, issues: [...SNAPSHOT.issues.slice(0, 2), web] });
  await issues(page).locator('[data-key="acme/web#3"]').click({ button: "right" });
  await item(page, "Status").click();
  await expect(menus(page)).toHaveCount(0);
  await expect(page.locator(".field-menu")).toContainText("Reading the options from GitHub…");
});

test("on a selected row it acts on the selection, as the bulk bar does; outside it, on the row", async ({ page }) => {
  await open(page);
  await page.keyboard.press("x");
  await page.keyboard.press("j");
  await page.keyboard.press("x");
  await expect(page.getByRole("toolbar", { name: "Bulk actions" })).toContainText("2 selected");

  await row(page, 3).click({ button: "right" });
  await expect(menu(page, "kuxyy/pard#3")).toBeVisible();
  await expect(item(page, "Copy link")).toBeVisible();
  await page.keyboard.press("Escape");

  await row(page, 1).click({ button: "right" });
  await expect(menu(page, "2 issues")).toBeVisible();
  await item(page, "Copy numbers").click();
  expect((await calls(page, "copy_text")).map((c) => c.args)).toEqual([{ text: "#1\n#2" }]);

  await page.keyboard.press("Shift+F10");
  await expect(menu(page, "2 issues")).toBeFocused();
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("End");
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("Enter");
  expect(await calls(page, "set_issue_planning")).toEqual([statusWrite(["I_1", "I_2"], "Done")]);
});

test("the board's cards have the same menu, by mouse and by keyboard", async ({ page }) => {
  await open(page);
  await chooseView(page, "Board");
  const board = page.getByRole("listbox", { name: "Issues board" });
  await board.locator('[data-key="kuxyy/pard#2"]').click({ button: "right" });
  await expect(menu(page, "kuxyy/pard#2")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(board).toBeFocused();

  await page.keyboard.press("Shift+F10");
  await expect(menu(page, "kuxyy/pard#2")).toBeFocused();
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(board).toBeFocused();
  expect(await calls(page, "set_issue_planning")).toEqual([statusWrite(["I_2"], "In progress")]);
});

test("the menu grows in and fades out; with reduced motion it comes and goes at once", async ({ page }) => {
  await open(page);
  const running = () =>
    page.locator(".context-menu-list").first().evaluate((el) => el.getAnimations().length);
  await page.keyboard.press("Shift+F10");
  expect(await running()).toBeGreaterThan(0);
  await page.keyboard.press("Escape");
  await expect(menus(page)).toHaveCount(0);

  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.keyboard.press("Shift+F10");
  await expect(menu(page)).toBeFocused();
  expect(await running()).toBe(0);
  await page.keyboard.press("Escape");
  await expect(page.locator(".context-menu-list")).toHaveCount(0);
});

test("closing keeps the menu, and its submenu, in the page until the exit transition ends", async ({ page }) => {
  await open(page);
  await recordMotion(page, ".context-menu-list");
  await page.keyboard.press("Shift+F10");
  await settled(menu(page));
  await page.keyboard.press("Escape");
  const exit = ["closed opacity to 0", "closed scale to 0.98"];
  await expect.poll(async () => (await recordedExits(page)).filter((m) => m.startsWith("closed"))).toEqual(exit);
  await expect(page.locator(".context-menu-list")).toHaveCount(0);

  await page.keyboard.press("Shift+F10");
  await page.keyboard.press("ArrowRight");
  await expect(menus(page)).toHaveCount(2);
  await settled(menu(page));
  await page.keyboard.press("Tab");
  // Both levels leave the same way.
  await expect.poll(async () => (await recordedExits(page)).length).toBe(3 * exit.length);
  await expect(page.locator(".context-menu-list")).toHaveCount(0);
});

test("near the bottom edge the keyboard menu opens above its row, never over it", async ({ page }) => {
  await open(page, {
    ...SNAPSHOT,
    issues: [
      ...SNAPSHOT.issues,
      plannedView(4, "Fourth issue", {}, { updated_at: "2026-12-05T00:00:00Z" }),
      plannedView(5, "Fifth issue", {}, { updated_at: "2026-12-04T00:00:00Z" }),
    ],
  });
  // The fifth row has a whole menu's room above it (the filter bar is one line since its menus
  // went behind one icon).
  for (let n = 0; n < 4; n += 1) await page.keyboard.press("j");
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#5");
  const box = await row(page, 5).boundingBox();
  if (!box) throw new Error("no row");
  await page.setViewportSize({ width: 1200, height: Math.ceil(box.y + box.height) + 60 });
  // A resize closes an open menu, so let the page hear this one before opening.
  await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  await page.keyboard.press("Shift+F10");
  const list = menu(page, "kuxyy/pard#5");
  await settled(list);
  const placed = await list.boundingBox();
  if (!placed) throw new Error("no menu");
  expect(placed.y + placed.height).toBeLessThanOrEqual(box.y);
  expect(await list.evaluate((el) => el.style.getPropertyValue("--surface-origin"))).toBe("left bottom");
});

test("past ten selected issues, Open on GitHub is disabled and shows why", async ({ page }) => {
  const many = Array.from({ length: 11 }, (_, n) => ({
    ...plannedView(n + 1, `Issue ${n + 1}`),
    updated_at: `2026-11-${String(28 - n).padStart(2, "0")}T00:00:00Z`,
  }));
  await open(page, { ...EMPTY_SNAPSHOT, issues: many, planning: [PARD_PLANNING] });
  for (let n = 0; n < many.length; n++) {
    await page.keyboard.press("x");
    await page.keyboard.press("j");
  }
  await expect(page.getByRole("toolbar", { name: "Bulk actions" })).toContainText("11 selected");
  await row(page, 11).click({ button: "right" });

  const disabled = item(page, "Open 11 on GitHub");
  await expect(disabled).toHaveAttribute("aria-disabled", "true");
  await expect(disabled).toHaveAccessibleDescription("Up to 10 at a time");
  const reason = disabled.locator(".context-menu-reason");
  await expect(reason).toBeVisible();
  expect(await reason.evaluate((el) => getComputedStyle(el).color)).toBe(await tokenRgb(page, "--text-muted"));
  expect(await disabled.evaluate((el) => getComputedStyle(el).color)).toBe(await tokenRgb(page, "--text-faint"));
  await settled(menu(page, "11 issues"));
  await snap(page, "test-results/context-menu-open-limit.png");
  await disabled.click({ force: true });
  expect(await calls(page, "open_on_github")).toEqual([]);
});

test("Estimate and Milestone are in the menu, for one issue and for a selection, each with a clearing choice", async ({ page }) => {
  await open(page);
  await row(page, 1).click({ button: "right" });
  await item(page, "Estimate").hover();
  const estimates = page.getByRole("menu", { name: "Estimate", exact: true });
  await expect(estimates.getByRole("menuitem")).toHaveText(["No estimate", "S", "M", "L"]);
  await estimates.getByRole("menuitem", { name: "L", exact: true }).click();
  await row(page, 1).click({ button: "right" });
  await item(page, "Milestone").hover();
  const milestones = page.getByRole("menu", { name: "Milestone", exact: true });
  await expect(milestones.getByRole("menuitem")).toHaveText(["No milestone", /v1/]);
  await milestones.getByRole("menuitem", { name: /v1/ }).click();

  await page.keyboard.press("x");
  await page.keyboard.press("j");
  await page.keyboard.press("x");
  await row(page, 2).click({ button: "right" });
  await item(page, "Milestone").hover();
  await page.getByRole("menu", { name: "Milestone", exact: true }).getByRole("menuitem", { name: "No milestone" }).click();
  expect((await calls(page, "set_issue_planning")).map((c) => c.args)).toEqual([
    { issueIds: ["I_1"], change: { kind: "Effort", name: "L" } },
    { issueIds: ["I_1"], change: { kind: "Milestone", title: "v1" } },
    { issueIds: ["I_1", "I_2"], change: { kind: "Milestone", title: null } },
  ]);
});
