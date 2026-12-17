import { expect, test, type Locator, type Page } from "@playwright/test";
import { answer, calls, emit, EMPTY_SNAPSHOT, mockIpc, projectView, snap, tokenRgb } from "./tauri-mock.ts";
import { expectOptions } from "./select.ts";

// How Sources is laid out (docs/design.md › Sources): three layers (the page, a card per section,
// a chosen Project's settings inset in it), one line per source, and settings that stay folded
// until asked for. What the choices do is in project-create.spec.ts and screens.spec.ts.

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };

const available = (id: string, title: string) => ({ id, title, owner: "kuxyy", closed: false, repositories: [] });
const FULL = projectView("PVT_full", "Roadmap", {
  status: [["Todo", "Todo"]],
  priority: [["High", "High"]],
  cycleName: "Cycle",
  cycles: ["Cycle 1"],
  extraFields: [{ id: "PVT_full_points", name: "Points", data_type: "Number" }],
});
const ROADMAP = { ...FULL, mapping: { ...FULL.mapping, estimate_field_id: "PVT_full_points" }, estimate_field_name: "Points" };
const PLANNING = projectView("PVT_plan", "Planning", { status: [["Todo", "Todo"]], priorityName: null });

async function open(page: Page, projects: { id: string; title: string }[], repos = ["kuxyy/pard"]) {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos, projects: projects.map((p) => ({ id: p.id, title: p.title })) },
    available_sources: {
      repos: [
        { full_name: "kuxyy/pard", private: false, archived: false },
        { full_name: "kuxyy/notes", private: true, archived: false },
      ],
      projects: projects.map((p) => available(p.id, p.title)),
    },
    set_sources: null,
    snapshot: { issues: [], project_items: [], projects },
    fetch: EMPTY_SNAPSHOT,
  });
  await page.goto("/");
  await page.getByRole("button", { name: "Sources", exact: true }).click();
  await expect(page.getByRole("listbox", { name: "Sources" })).toBeFocused();
  // Two boxes are compared below: a font that lands between the reads would move the second.
  await page.evaluate(() => document.fonts.ready.then(() => undefined));
}

const card = (page: Page, section: string) => page.getByRole("group", { name: section, exact: true }).locator(".source-card");
const settingsOf = (page: Page, title: string) => page.getByRole("group", { name: `Settings of ${title}`, exact: true });
const toggleOf = (page: Page, title: string) => page.getByRole("button", { name: `Settings of ${title}`, exact: true });

async function box(target: Locator) {
  const found = await target.boundingBox();
  if (found === null) throw new Error("not on screen");
  return found;
}

test("the page, the section cards and a Project's settings are three layers", async ({ page }) => {
  await open(page, [PLANNING]);
  const [elevated, panel, line] = [
    await tokenRgb(page, "--bg-elevated"),
    await tokenRgb(page, "--bg-panel"),
    await tokenRgb(page, "--border-subtle"),
  ];
  for (const section of ["Repositories", "Projects"]) {
    await expect(card(page, section)).toHaveCSS("background-color", elevated);
    await expect(card(page, section)).toHaveCSS("border-top-color", line);
    await expect(card(page, section)).toHaveCSS("border-top-left-radius", "10px");
  }
  const settings = settingsOf(page, "Planning");
  await expect(settings).toHaveCSS("background-color", panel);
  await expect(settings).toHaveCSS("border-top-color", line);
  // The settings sit inside the Projects card, with room around them.
  const [outer, inner] = [await box(card(page, "Projects")), await box(settings)];
  expect(inner.x).toBeGreaterThan(outer.x);
  expect(inner.x + inner.width).toBeLessThan(outer.x + outer.width);
  expect(inner.y + inner.height).toBeLessThan(outer.y + outer.height);
  await snap(page, "test-results/sources-one-project.png");
});

test("the focused list marks its current row and draws no ring around the whole page", async ({ page }) => {
  await open(page, [PLANNING]);
  const list = page.getByRole("listbox", { name: "Sources" });
  await page.keyboard.press("ArrowDown");
  await expect(list).toBeFocused();
  await expect(list).toHaveCSS("outline-style", "none");
  const current = page.getByRole("option", { name: "kuxyy/notes" });
  await expect(list).toHaveAttribute("aria-activedescendant", (await current.getAttribute("id")) ?? "");
  await expect(page.locator(".source-row.active")).toHaveCount(1);
  // It rests dim and lights up under the pointer, like every selection (docs/design.md › Selection).
  await page.mouse.move(0, 0);
  await expect(page.locator(".source-row.active")).toHaveCSS("background-color", await tokenRgb(page, "--bg-selected-rest"));
  await page.locator(".source-row.active").hover();
  await expect(page.locator(".source-row.active")).toHaveCSS("background-color", await tokenRgb(page, "--bg-selected"));
  await expect(page.locator(".source-row.active")).toContainText("kuxyy/notes");
});

test("a repository and its Project share one line", async ({ page }) => {
  await open(page, [PLANNING], ["kuxyy/pard", "kuxyy/notes"]);
  for (const repo of ["kuxyy/pard", "kuxyy/notes"]) {
    const option = await box(page.getByRole("option", { name: repo }));
    const project = await box(page.getByRole("group", { name: `Project of ${repo}` }));
    expect(Math.abs(option.y + option.height / 2 - (project.y + project.height / 2))).toBeLessThanOrEqual(2);
    expect(project.x).toBeGreaterThanOrEqual(option.x + option.width);
  }
  // Linked: only the Project's name. Not linked: what it needs and the choice.
  await expect(page.getByRole("group", { name: "Project of kuxyy/pard" })).toHaveText("Planning");
  await expect(page.getByRole("group", { name: "Project of kuxyy/notes" })).toContainText("Needs a Project");
  await expectOptions(page.getByRole("combobox", { name: "Project of kuxyy/notes" }), [
    "Choose a Project",
    "New Project",
    "Planning",
  ]);
});

test("the only chosen Project starts with its settings open", async ({ page }) => {
  await open(page, [PLANNING]);
  await expect(toggleOf(page, "Planning")).toHaveAttribute("aria-expanded", "true");
  await expect(settingsOf(page, "Planning")).toBeVisible();
  await toggleOf(page, "Planning").click();
  await expect(settingsOf(page, "Planning")).toBeHidden();
});

test("with several chosen Projects the settings start folded, and each opens on its own", async ({ page }) => {
  await open(page, [ROADMAP, PLANNING]);
  for (const title of ["Roadmap", "Planning"]) {
    await expect(toggleOf(page, title)).toHaveAttribute("aria-expanded", "false");
    await expect(settingsOf(page, title)).toBeHidden();
  }
  // Folded, a row still says what its Project lacks, and says nothing when nothing is missing.
  const projects = card(page, "Projects");
  await expect(projects.getByText("3 fields not set")).toHaveCount(1);
  await expect(projects.getByText(/not set/)).toHaveCount(1);
  await snap(page, "test-results/sources-folded.png");

  // Opening one neither toggles the Project nor opens the other.
  await toggleOf(page, "Planning").click();
  await expect(settingsOf(page, "Planning")).toBeVisible();
  await expect(settingsOf(page, "Roadmap")).toBeHidden();
  await expect(page.getByRole("option", { name: "Planning" })).toHaveAttribute("aria-selected", "true");
  expect(await calls(page, "set_sources")).toHaveLength(0);
  await snap(page, "test-results/sources-unfolded.png");
});

test("the settings work by keyboard, and Esc gives the keys back to the list", async ({ page }) => {
  await open(page, [ROADMAP, PLANNING]);
  const toggle = toggleOf(page, "Planning");
  // Folded settings take no focus: the next stop after one toggle is the other.
  await toggleOf(page, "Roadmap").focus();
  await page.keyboard.press("Tab");
  await expect(toggle).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(toggle).toHaveAttribute("aria-expanded", "true");
  // The fields take the focus from the first frame of the way open.
  await expect(settingsOf(page, "Planning")).toBeVisible();
  await page.keyboard.press("Tab");
  await expect(page.getByRole("combobox", { name: "Status field of Planning" })).toBeFocused();

  // Arrows on a setting do not move the list's current row.
  const list = page.getByRole("listbox", { name: "Sources" });
  const before = await list.getAttribute("aria-activedescendant");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Escape"); // closes the Select
  await page.keyboard.press("Escape"); // leaves the settings
  await expect(list).toBeFocused();
  await expect(list).toHaveAttribute("aria-activedescendant", before ?? "");
  await expect(page.getByRole("heading", { name: "Sources" })).toBeVisible();

  await toggle.focus();
  await page.keyboard.press("Escape");
  await expect(list).toBeFocused();
  expect(await calls(page, "set_sources")).toHaveLength(0);
});

test("a Project not read yet says so on its line and has no settings", async ({ page }) => {
  await open(page, [projectView("PVT_new", "Fresh", { fieldsLoaded: false })]);
  await expect(card(page, "Projects")).toContainText("Fields detected on first read");
  await expect(toggleOf(page, "Fresh")).toHaveCount(0);
});

test("a change GitHub refused shows even with the settings folded", async ({ page }) => {
  await open(page, [ROADMAP, PLANNING]);
  await answer(page, "fetch", {
    issues: [],
    project_items: [],
    projects: [{ ...PLANNING, write: { state: "Rejected", reason: "Name has already been taken" } }],
  });
  await emit(page, "changed", { entity: "Projects", ids: ["PVT_plan"] });
  await expect(settingsOf(page, "Planning")).toBeHidden();
  await expect(card(page, "Projects").getByRole("alert")).toHaveText(
    "GitHub refused the change: Name has already been taken",
  );
});

test("an account with nothing to offer is not told its search failed", async ({ page }) => {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: [], projects: [] },
    available_sources: { repos: [], projects: [] },
    snapshot: EMPTY_SNAPSHOT,
    fetch: EMPTY_SNAPSHOT,
  });
  await page.goto("/");
  await expect(card(page, "Repositories")).toHaveText("No repositories to show.");
  await expect(card(page, "Projects")).toHaveText("No Projects to show.");
  await page.getByRole("searchbox", { name: "Search sources" }).fill("pard");
  await expect(card(page, "Repositories")).toHaveText("No repository matches.");
  await expect(card(page, "Projects")).toHaveText("No Project matches.");
});

test("the palette runs the settings on screen, named by Project, and unfolds the others", async ({ page }) => {
  await open(page, [ROADMAP, PLANNING]);
  const query = page.getByRole("combobox", { name: "Search commands" });
  const found = page.getByRole("listbox", { name: "Commands" });
  await page.keyboard.press("Control+k");
  await query.fill("priority field");
  await expect(found.getByRole("option")).toHaveCount(0);
  await query.fill("settings of planning");
  await query.press("Enter");
  await expect(settingsOf(page, "Planning")).toBeVisible();

  await page.keyboard.press("Control+k");
  await query.fill("change priority field");
  await expect(found.getByRole("option")).toHaveCount(1);
  await expect(found.getByRole("option")).toContainText("Settings of Planning");
  await query.press("Enter");
  const priority = page.getByRole("combobox", { name: "Priority field of Planning" });
  await expect(priority).toBeFocused();
  await expect(priority).toHaveAttribute("aria-expanded", "true");
});

for (const width of [1200, 800]) {
  test(`at ${width} px nothing is cut off sideways`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await open(page, [PLANNING], ["kuxyy/pard"]);
    await page.getByRole("option", { name: "kuxyy/notes" }).click(); // the widest line: a choice and a title
    await expect(page.getByRole("textbox", { name: "Title of the new Project of kuxyy/notes" })).toBeVisible();
    const list = page.getByRole("listbox", { name: "Sources" });
    expect(await list.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0);
    for (const part of [settingsOf(page, "Planning"), card(page, "Repositories"), card(page, "Projects")]) {
      expect(await part.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0);
    }
    await snap(page, `test-results/sources-${width}.png`);
  });
}
