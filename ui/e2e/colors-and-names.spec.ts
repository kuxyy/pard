import { expect, test, type Locator, type Page } from "@playwright/test";
import { calls, EMPTY_SNAPSHOT, mockIpc, PARD_PLANNING, pardProjectView, plannedView, savedViewView, snap, tokenRgb } from "./tauri-mock.ts";
import { expectHint } from "./tooltip.ts";

// A pard project and a saved view wear a color of their own, picked over the icons as in Linear,
// and a new project takes its name from the repositories picked for it (2026-12-21).

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };
const REPOS = ["kuxyy/pard", "kuxyy/haven", "acme/docs"];
const NAMES = ["No color", "Red", "Orange", "Yellow", "Green", "Teal", "Blue", "Purple", "Pink"];

async function start(page: Page, extra: Record<string, unknown> = {}) {
  const projects = [
    { ...pardProjectView("pp_1", "Core", ["kuxyy/pard"], "rocket"), color: "green" },
    pardProjectView("pp_2", "Plain", ["kuxyy/haven"], "globe"),
    { ...pardProjectView("pp_3", "Newer", ["acme/docs"], "bug"), color: "turquoise" },
  ];
  const saved_views = [{ ...savedViewView("sv_1", "Urgent", { project_id: null, pinned: true, icon: "flame" }), color: "red" }];
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: REPOS },
    available_sources: { repos: [] },
    snapshot: { ...EMPTY_SNAPSHOT, issues: [plannedView(1, "Fix the sync loop", { status: ["Todo", "Planned"] })], planning: [PARD_PLANNING], pard_projects: projects, saved_views },
    fetch: { ...EMPTY_SNAPSHOT, pard_projects: projects, saved_views },
    save_pard_project: "pp_9",
    save_saved_view: "sv_9",
    ...extra,
  });
  await page.goto("/");
  await expect(page.locator(".sidebar")).toBeVisible();
}

const sidebar = (page: Page) => page.locator(".sidebar");
const editor = (page: Page) => page.getByRole("dialog", { name: /project$/ });
const nameField = (page: Page) => editor(page).getByRole("textbox", { name: "Name" });
const swatches = (page: Page) => page.getByRole("radiogroup", { name: "Color" });
const repo = (page: Page, name: string) => editor(page).getByRole("checkbox", { name });
const colorOf = (icon: Locator) => icon.evaluate((el) => getComputedStyle(el).color);
const selection = (page: Page) => nameField(page).evaluate((el: HTMLInputElement) => el.value.slice(el.selectionStart ?? 0, el.selectionEnd ?? 0));

async function newProject(page: Page) {
  await page.keyboard.press("Control+k");
  await page.keyboard.type("New project");
  await page.keyboard.press("Enter");
  await expect(editor(page)).toBeVisible();
}

test("the sidebar draws each project and view in its color, and in the text's when it has none", async ({ page }) => {
  await start(page);
  const [green, red] = [await tokenRgb(page, "--hue-green"), await tokenRgb(page, "--hue-red")];
  const colors = (name: string) => sidebar(page).locator("[data-project]").filter({ hasText: name }).locator("svg").evaluateAll((all) => all.map((el) => getComputedStyle(el).color));
  expect(await colors("Core")).toContain(green);
  const plain = await colors("Plain");
  expect(await colors("Newer"), "a color this version does not know draws as none").toEqual(plain);
  expect(plain).not.toContain(green);
  const view = sidebar(page).getByRole("button", { name: "Urgent" });
  expect(await view.locator("svg").evaluateAll((all) => all.map((el) => getComputedStyle(el).color))).toContain(red);
  await snap(page, "test-results/colors-sidebar.png");
});

test("the swatches sit over the icons: a click picks, the picker stays open and the icon changes at once", async ({ page }) => {
  await start(page);
  await newProject(page);
  const button = editor(page).getByRole("button", { name: /^Project icon: / });
  await button.click();
  await expect(swatches(page).getByRole("radio")).toHaveCount(9);
  expect(await swatches(page).getByRole("radio").evaluateAll((all) => all.map((el) => el.getAttribute("aria-label")))).toEqual(NAMES);
  await expect(swatches(page).getByRole("radio", { name: "No color" })).toBeChecked();
  const [row, find] = [await swatches(page).boundingBox(), await page.getByRole("combobox", { name: "Find an icon" }).boundingBox()];
  expect(row?.y ?? 0).toBeLessThan(find?.y ?? 0);
  await expectHint(page, swatches(page).getByRole("radio", { name: "Blue" }), "Blue");

  await swatches(page).getByRole("radio", { name: "Blue" }).click();
  await expect(swatches(page).getByRole("radio", { name: "Blue" })).toBeChecked();
  expect(await colorOf(button.locator("svg").first())).toBe(await tokenRgb(page, "--hue-blue"));
  await snap(page, "test-results/colors-picker.png");

  await page.getByRole("option", { name: "Rocket", exact: true }).first().click();
  await repo(page, "kuxyy/pard").click();
  await page.keyboard.press("Control+Enter");
  await expect.poll(async () => (await calls(page, "save_pard_project")).map((c) => c.args)).toEqual([
    { draft: { id: null, name: "pard", icon: "rocket", color: "blue", sources: [{ repo: "kuxyy/pard", label: null }] } },
  ]);
});

test("the swatches work by keyboard, and Esc closes the picker, not the editor", async ({ page }) => {
  await start(page);
  await newProject(page);
  await editor(page).getByRole("button", { name: /^Project icon: / }).click();
  await expect(page.getByRole("combobox", { name: "Find an icon" })).toBeFocused();
  await page.keyboard.press("Shift+Tab");
  await expect(swatches(page).getByRole("radio", { name: "No color" })).toBeFocused();
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowRight");
  await expect(swatches(page).getByRole("radio", { name: "Orange" })).toBeFocused();
  await expect(swatches(page).getByRole("radio", { name: "Orange" })).toBeChecked();
  await page.keyboard.press("ArrowLeft");
  await expect(swatches(page).getByRole("radio", { name: "Red" })).toBeChecked();
  await page.keyboard.press("Escape");
  await expect(swatches(page)).toHaveCount(0);
  await expect(editor(page)).toBeVisible();
});

test("a view gets a color the same way, and keeps it when it is updated in place", async ({ page }) => {
  await start(page);
  await page.getByRole("button", { name: "Create view" }).click();
  const dialog = page.getByRole("dialog", { name: /view$/i });
  await dialog.getByRole("button", { name: /^View icon: / }).click();
  await swatches(page).getByRole("radio", { name: "Purple" }).click();
  await page.keyboard.press("Escape");
  await dialog.getByRole("textbox").first().fill("Mine");
  await page.keyboard.press("Control+Enter");
  await expect.poll(async () => (await calls(page, "save_saved_view")).map((c) => (c.args as { draft: { name: string; color: string | null } }).draft)).toMatchObject([{ name: "Mine", color: "purple" }]);

  await sidebar(page).getByRole("button", { name: "Urgent" }).click();
  await page.locator(".issue-list .filters input").first().fill("sync");
  await page.getByRole("button", { name: "Update view" }).click();
  await expect.poll(async () => (await calls(page, "save_saved_view")).map((c) => (c.args as { draft: { id: string | null; color: string | null } }).draft).at(-1)).toMatchObject({ id: "sv_1", color: "red" });
});

test("picking repositories names a new project; the name is selected on a click and typing replaces it", async ({ page }) => {
  await start(page);
  await newProject(page);
  await expect(nameField(page)).toHaveValue("");
  await repo(page, "kuxyy/pard").click();
  await expect(nameField(page)).toHaveValue("pard");
  await repo(page, "kuxyy/haven").click();
  await expect(nameField(page)).toHaveValue("pard - haven");
  await snap(page, "test-results/project-name-suggested.png");

  await nameField(page).click();
  expect(await selection(page)).toBe("pard - haven");
  await page.keyboard.type("Core");
  await expect(nameField(page)).toHaveValue("Core");
  // It is the user's now: repositories leave it alone and a click only places the caret.
  await repo(page, "acme/docs").click();
  await expect(nameField(page)).toHaveValue("Core");
  await nameField(page).click();
  expect(await selection(page)).toBe("");
});

test("by keyboard, Tab into the suggested name selects it too", async ({ page }) => {
  await start(page);
  await newProject(page);
  await repo(page, "kuxyy/pard").focus();
  await page.keyboard.press("Space");
  await expect(nameField(page)).toHaveValue("pard");
  await page.keyboard.press("Shift+Tab");
  await expect(nameField(page)).toBeFocused();
  expect(await selection(page)).toBe("pard");
});
