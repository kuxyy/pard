import { expect, test, type Page } from "@playwright/test";
import { answer, byArg, calls, deferred, emit, EMPTY_SNAPSHOT, issueView, mockIpc, pardProjectView, refused, settle, snap } from "./tauri-mock.ts";
import { KEYLINE } from "../src/icons/keyline.ts";
import { UNFILED_DRAWING } from "../src/icons/project-icons.ts";
import { pickOption } from "./select.ts";
import { expectHint } from "./tooltip.ts";

// Pard projects on screen (ADR-0013): the sidebar, the editor, the scope and Sources.

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };
const REPOS = ["acme/api", "acme/web", "acme/docs"];

const inRepo = (number: number, repo: string, title: string, labels: string[] = [], state = "Open") => ({
  ...issueView(number, title),
  repo,
  state,
  labels: labels.map((name) => ({ name, color: name === "bug" ? "d73a4a" : "0075ca" })),
});
const ISSUES = [
  inRepo(1, "acme/api", "Fix the login"),
  inRepo(2, "acme/api", "Bug in the parser", ["bug"]),
  inRepo(3, "acme/web", "Button color", ["ui"]),
  inRepo(4, "acme/web", "Page crash", ["bug"]),
  inRepo(5, "acme/web", "Plain web issue"),
  inRepo(6, "acme/docs", "Docs typo"),
];
const WEB_LABELS = {
  repo: "acme/web",
  labels: [
    { name: "ui", color: "0075ca" },
    { name: "bug", color: "d73a4a" },
  ],
  assignees: [],
};

const BACKEND = pardProjectView("pp_1", "Backend", ["acme/api"], "Rocket");
const WEB = pardProjectView("pp_2", "Web", [["acme/web", "ui"]], "Globe");

type Project = ReturnType<typeof pardProjectView>;

async function start(page: Page, projects: Project[], extra: Record<string, unknown> = {}, repos = REPOS) {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos },
    available_sources: { repos: repos.map((full_name) => ({ full_name, private: false, archived: false })) },
    set_sources: null,
    snapshot: { ...EMPTY_SNAPSHOT, issues: ISSUES, pard_projects: projects },
    fetch: { ...EMPTY_SNAPSHOT, pard_projects: projects },
    repo_issue_options: [WEB_LABELS],
    ...extra,
  });
  await page.goto("/");
  await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
}

const sidebar = (page: Page) => page.locator(".sidebar");
const projectsNav = (page: Page) => sidebar(page).getByRole("navigation", { name: "Projects" });
const exactly = (text: string) => new RegExp(`^${text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}$`);
const entry = (page: Page, name: string) =>
  projectsNav(page)
    .locator("[data-project], [data-entry=\"unfiled\"]")
    .filter({ has: page.locator(".sidebar-label", { hasText: exactly(name) }) });
const projectIssues = (page: Page, name: string) =>
  projectsNav(page).getByRole("group", { name }).getByRole("button", { name: "Issues" });
const openSources = async (page: Page) => {
  await sidebar(page).getByRole("button", { name: "pard menu" }).click();
  await sidebar(page).getByRole("menuitem", { name: /Sources/ }).click();
};
const title = (page: Page) => page.getByRole("heading", { level: 1 });
const editor = (page: Page) => page.getByRole("dialog", { name: /project$/ });
const shown = (page: Page) =>
  page.locator(".issue-row").evaluateAll((all) => all.map((row) => row.getAttribute("data-key") ?? "").sort());
const saveCalls = async (page: Page) => (await calls(page, "save_pard_project")).map((c) => c.args);

/** A right click on a project's entry, then the menu. */
async function menuOf(page: Page, name: string) {
  await entry(page, name).click({ button: "right" });
  const menu = page.getByRole("menu", { name: `${name} actions` });
  await expect(menu).toBeVisible();
  return menu;
}

test("a new project is made by keyboard alone, and what Save sends is exactly what was typed", async ({ page }) => {
  await start(page, []);
  await expect(title(page)).toHaveText("All issues");

  // The palette opens the editor, with the name focused.
  await page.keyboard.press("Control+k");
  await page.keyboard.type("New project");
  await page.keyboard.press("Enter");
  await expect(editor(page)).toBeVisible();
  await expect(editor(page).getByRole("heading", { name: "New project" })).toBeVisible();
  await expect(editor(page).getByRole("textbox", { name: "Name" })).toBeFocused();
  await page.keyboard.type("Backend");

  // The icon: Shift+Tab to its button, open the picker, one arrow right, Enter.
  await page.keyboard.press("Shift+Tab");
  const iconButton = editor(page).getByRole("button", { name: "Project icon: Box" });
  await expect(iconButton).toBeFocused();
  await page.keyboard.press("Enter");
  const find = editor(page).getByRole("combobox", { name: "Find an icon" });
  await expect(find).toBeFocused();
  const grid = editor(page).getByRole("listbox", { name: "Icons" });
  // Box and Rocket are under Suggested and again in their group.
  const suggested = grid.getByRole("group", { name: "Suggested" });
  await expect(suggested.getByRole("option", { name: "Box", exact: true })).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("ArrowRight");
  await expect(find).toHaveAttribute("aria-activedescendant", (await suggested.getByRole("option", { name: "Rocket", exact: true }).getAttribute("id")) ?? "");
  await page.keyboard.press("Enter");
  await expect(grid).toHaveCount(0);
  await expect(editor(page).getByRole("button", { name: "Project icon: Rocket" })).toBeFocused();

  // The repositories: the first one, with Space.
  await page.keyboard.press("Tab");
  await expect(editor(page).getByRole("textbox", { name: "Name" })).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(editor(page).getByRole("checkbox", { name: "acme/api" })).toBeFocused();
  await page.keyboard.press("Space");
  await expect(editor(page).getByRole("checkbox", { name: "acme/api" })).toBeChecked();
  await expect(editor(page).getByText("2 issues")).toBeVisible();
  await page.keyboard.press("Control+Enter");

  await expect.poll(() => saveCalls(page)).toEqual([
    { draft: { id: null, name: "Backend", icon: "rocket", color: null, sources: [{ repo: "acme/api", label: null }] } },
  ]);
  // Saving a new project opens it.
  await expect(editor(page)).toHaveCount(0);
  await expect(title(page)).toHaveText("Backend");
  await expect(projectIssues(page, "Backend")).toHaveAttribute("aria-current", "page");
  await expect.poll(() => shown(page)).toEqual(["acme/api#1", "acme/api#2"]);
});

test("a label source is made end to end, and the list then shows only those issues", async ({ page }) => {
  await start(page, []);
  await projectsNav(page).getByRole("button", { name: "New project" }).first().click();
  const dialog = editor(page);
  await dialog.getByRole("textbox", { name: "Name" }).fill("Crashes");
  await dialog.getByRole("checkbox", { name: "acme/web" }).check();
  await pickOption(dialog.getByRole("combobox", { name: "What goes in from acme/web" }), "Only some labels");

  // Saving with no label says what is missing, in its line, and sends nothing.
  await page.keyboard.press("Control+Enter");
  await expect(dialog.getByText("Add a label")).toBeVisible();
  expect(await saveCalls(page)).toEqual([]);

  await dialog.getByRole("button", { name: "Add a label from acme/web" }).click();
  const menu = page.getByRole("dialog", { name: "Add a label from acme/web" });
  await expect(menu.getByRole("option")).toHaveText(["bug", "ui"]);
  await menu.getByRole("option", { name: "bug" }).click();
  await expect(dialog.getByText("Add a label")).toHaveCount(0);
  await expect(dialog.locator(".project-editor-pill")).toHaveText(/bug/);
  // The label picked is not offered twice.
  await dialog.getByRole("button", { name: "Add a label from acme/web" }).click();
  await expect(page.getByRole("dialog", { name: "Add a label from acme/web" }).getByRole("option")).toHaveText(["ui"]);
  await page.keyboard.press("Escape");
  await expect(editor(page)).toBeVisible();
  await expect(dialog.getByText("1 issue", { exact: true })).toBeVisible();
  await dialog.getByRole("button", { name: "Save" }).click();

  await expect.poll(() => saveCalls(page)).toEqual([
    { draft: { id: null, name: "Crashes", icon: "box", color: null, sources: [{ repo: "acme/web", label: "bug" }] } },
  ]);
  await expect(title(page)).toHaveText("Crashes");
  await expect.poll(() => shown(page)).toEqual(["acme/web#4"]);
});

test("editing keeps the project's id, shows what it holds and sends the new draft", async ({ page }) => {
  await start(page, [BACKEND, WEB]);
  await (await menuOf(page, "Backend")).getByRole("menuitem", { name: "Edit" }).click();
  const dialog = editor(page);
  await expect(dialog.getByRole("heading", { name: "Edit project" })).toBeVisible();
  await expect(dialog.getByRole("textbox", { name: "Name" })).toHaveValue("Backend");
  await expect(dialog.getByRole("button", { name: "Project icon: Rocket" })).toBeVisible();
  await expect(dialog.getByRole("checkbox", { name: "acme/api" })).toBeChecked();
  await expect(dialog.getByRole("checkbox", { name: "acme/web" })).not.toBeChecked();
  await dialog.getByRole("textbox", { name: "Name" }).fill("Core");
  await dialog.getByRole("checkbox", { name: "acme/docs" }).check();
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect.poll(() => saveCalls(page)).toEqual([
    {
      draft: {
        id: "pp_1",
        name: "Core",
        icon: "rocket",
        color: null,
        sources: [
          { repo: "acme/api", label: null },
          { repo: "acme/docs", label: null },
        ],
      },
    },
  ]);
  // Editing is not creating: the open scope stays, and its entry is renamed.
  const renamed = [pardProjectView("pp_1", "Core", ["acme/api", "acme/docs"], "Rocket"), WEB];
  await answer(page, "fetch", { ...EMPTY_SNAPSHOT, pard_projects: renamed });
  await emit(page, "changed", { entity: "PardProjects", ids: ["pp_1"] });
  await expect(entry(page, "Core")).toBeVisible();
  await expect(entry(page, "Backend")).toHaveCount(0);
});

test("an engine refusal shows where it belongs, keeps what was typed and clears when edited", async ({ page }) => {
  await start(page, [], { save_pard_project: refused("name-taken", "There is already a project named “Backend”.") });
  await projectsNav(page).getByRole("button", { name: "New project" }).first().click();
  const dialog = editor(page);
  const name = dialog.getByRole("textbox", { name: "Name" });
  await name.fill("Backend");
  await dialog.getByRole("checkbox", { name: "acme/api" }).check();
  await dialog.getByRole("button", { name: "Save" }).click();

  // A name refusal: under the name, tied to it, focus back on it.
  const nameError = dialog.getByRole("alert").filter({ hasText: "There is already a project named" });
  await expect(nameError).toBeVisible();
  await expect(name).toHaveAttribute("aria-invalid", "true");
  await expect(name).toHaveAttribute("aria-describedby", (await nameError.getAttribute("id")) ?? "");
  await expect(name).toBeFocused();
  await expect(name).toHaveValue("Backend");
  await expect(dialog.getByRole("checkbox", { name: "acme/api" })).toBeChecked();
  await name.fill("Backend 2");
  await expect(nameError).toHaveCount(0);

  // A source refusal: under the list.
  await answer(page, "save_pard_project", refused("no-source", "Choose at least one repository for the project."));
  await dialog.getByRole("button", { name: "Save" }).click();
  const sourcesError = dialog.getByRole("alert").filter({ hasText: "Choose at least one repository" });
  await expect(sourcesError).toBeVisible();
  const list = dialog.getByRole("group", { name: "Repositories" });
  await expect(list).toHaveAttribute("aria-invalid", "true");
  expect(await sourcesError.evaluate((el, node) => !!(el.compareDocumentPosition(node as Node) & Node.DOCUMENT_POSITION_PRECEDING), await list.elementHandle())).toBe(true);

  // Any other refusal: at the foot, by the buttons.
  await answer(page, "save_pard_project", refused("storage", "pard could not store the project: disk full"));
  await dialog.getByRole("button", { name: "Save" }).click();
  const foot = dialog.getByRole("alert").filter({ hasText: "disk full" });
  await expect(foot).toBeVisible();
  await expect(dialog.getByRole("alert")).toHaveCount(1);
  await expect(dialog.getByRole("textbox", { name: "Name" })).toHaveValue("Backend 2");
  expect((await saveCalls(page)).length).toBe(3);
});

test("Esc leaves at once with nothing typed, and asks before dropping what was", async ({ page }) => {
  await start(page, []);
  await projectsNav(page).getByRole("button", { name: "New project" }).first().click();
  await expect(editor(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(editor(page)).toHaveCount(0);

  await projectsNav(page).getByRole("button", { name: "New project" }).first().click();
  await page.keyboard.type("Draft");
  await page.keyboard.press("Escape");
  const ask = page.getByRole("alertdialog", { name: "Discard your changes?" });
  await expect(ask).toBeVisible();
  await expect(editor(page)).toBeVisible();
  // Esc again goes back to the text; Enter discards.
  await page.keyboard.press("Escape");
  await expect(ask).toHaveCount(0);
  await expect(editor(page).getByRole("textbox", { name: "Name" })).toBeFocused();
  await expect(editor(page).getByRole("textbox", { name: "Name" })).toHaveValue("Draft");
  await page.keyboard.press("Escape");
  await expect(ask.getByRole("button", { name: "Discard" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(editor(page)).toHaveCount(0);
  expect(await saveCalls(page)).toEqual([]);
});

test("saving twice quickly sends once", async ({ page }) => {
  await start(page, [], { save_pard_project: { $deferred: "save" } });
  await projectsNav(page).getByRole("button", { name: "New project" }).first().click();
  await editor(page).getByRole("textbox", { name: "Name" }).fill("Once");
  await editor(page).getByRole("checkbox", { name: "acme/api" }).check();
  await page.keyboard.press("Control+Enter");
  await page.keyboard.press("Control+Enter");
  await editor(page).getByRole("button", { name: "Save" }).click();
  await expect.poll(async () => (await saveCalls(page)).length).toBe(1);
  // The engine answers once; still one call, and the editor closes.
  await settle(page, "save", "pp_made");
  await expect(editor(page)).toHaveCount(0);
  expect((await saveCalls(page)).length).toBe(1);
});

test("Delete asks first, says the issues stay on GitHub, and the open scope falls back to All issues", async ({ page }) => {
  await start(page, [BACKEND, WEB]);
  await expect(title(page)).toHaveText("Backend");
  await (await menuOf(page, "Backend")).getByRole("menuitem", { name: "Delete" }).click();
  const ask = page.getByRole("alertdialog", { name: "Delete Backend?" });
  await expect(ask).toContainText("Its issues stay on GitHub.");
  // Cancel keeps it.
  await page.keyboard.press("Escape");
  await expect(ask).toHaveCount(0);
  expect(await calls(page, "delete_pard_project")).toEqual([]);
  await expect(entry(page, "Backend")).toBeVisible();

  await (await menuOf(page, "Backend")).getByRole("menuitem", { name: "Delete" }).click();
  await ask.getByRole("button", { name: "Delete" }).click();
  expect((await calls(page, "delete_pard_project")).map((c) => c.args)).toEqual([{ id: "pp_1" }]);
  await expect(entry(page, "Backend")).toHaveCount(0);
  await expect(title(page)).toHaveText("All issues");
  // The focus goes to the project that took its place.
  await expect(entry(page, "Web")).toBeFocused();

  // Deleting the last one leaves the focus on All issues.
  await (await menuOf(page, "Web")).getByRole("menuitem", { name: "Delete" }).click();
  await page.getByRole("alertdialog").getByRole("button", { name: "Delete" }).click();
  await expect(sidebar(page).getByRole("button", { name: "All issues", exact: true })).toBeFocused();
  await expect(projectsNav(page).getByRole("button", { name: "New project" })).toHaveCount(2);
});

test("a project is moved through its menu, the ends lack the move that goes nowhere", async ({ page }) => {
  await start(page, [BACKEND, WEB]);
  const names = () => projectsNav(page).locator("[data-project] .sidebar-label").allTextContents();
  expect(await names()).toEqual(["Backend", "Web"]);
  let menu = await menuOf(page, "Backend");
  await expect(menu.getByRole("menuitem")).toHaveText(["New view", "Edit", "Move down", "Delete"]);
  await menu.getByRole("menuitem", { name: "Move down" }).click();
  expect((await calls(page, "reorder_pard_projects")).map((c) => c.args)).toEqual([{ ids: ["pp_2", "pp_1"] }]);
  await expect.poll(names).toEqual(["Web", "Backend"]);
  menu = await menuOf(page, "Backend");
  await expect(menu.getByRole("menuitem")).toHaveText(["New view", "Edit", "Move up", "Delete"]);
  await page.keyboard.press("Escape");
  // The keyboard opens the same menu on the focused entry, and gives the focus back.
  await entry(page, "Web").focus();
  await page.keyboard.press("Shift+F10");
  await expect(page.getByRole("menu", { name: "Web actions" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(entry(page, "Web")).toBeFocused();
});

test("a project is moved by dragging, with an insertion line; a refused reorder is put back and says why", async ({ page }) => {
  await start(page, [BACKEND, WEB, pardProjectView("pp_3", "Docs", ["acme/docs"])]);
  const names = () => projectsNav(page).locator("[data-project] .sidebar-label").allTextContents();
  await entry(page, "Docs").dragTo(entry(page, "Backend"), { targetPosition: { x: 40, y: 3 } });
  expect((await calls(page, "reorder_pard_projects")).map((c) => c.args)).toEqual([{ ids: ["pp_3", "pp_1", "pp_2"] }]);
  await expect.poll(names).toEqual(["Docs", "Backend", "Web"]);

  // A refusal: the list goes back to the engine's order, with the reason.
  await answer(page, "reorder_pard_projects", refused("reorder-unknown", "The new order names a project that does not exist anymore. Reorder again."));
  await entry(page, "Web").dragTo(entry(page, "Docs"), { targetPosition: { x: 40, y: 3 } });
  await expect(projectsNav(page).getByRole("alert")).toHaveText(/Reorder again/);
  await expect.poll(names).toEqual(["Backend", "Web", "Docs"]);
});

test("the insertion line shows while dragging", async ({ page }) => {
  await start(page, [BACKEND, WEB]);
  const source = entry(page, "Web");
  const target = entry(page, "Backend");
  await source.hover();
  await page.mouse.down();
  const box = await target.boundingBox();
  if (box === null) throw new Error("not on screen");
  await page.mouse.move(box.x + 40, box.y + 4, { steps: 6 });
  await expect(target).toHaveAttribute("data-drop", "before");
  await page.mouse.up();
  await expect(target).not.toHaveAttribute("data-drop", "before");
});

test("Not in a project appears, counts and goes away live as changes arrive", async ({ page }) => {
  await start(page, [BACKEND]);
  const unfiled = entry(page, "Not in a project");
  // Web and docs have 4 open issues no project holds.
  await expect(unfiled).toBeVisible();
  await expect(unfiled.locator(".sidebar-count")).toHaveText("4");
  // It comes last, below every project.
  expect(await projectsNav(page).locator('[data-project] .sidebar-label, [data-entry="unfiled"] .sidebar-label').allTextContents()).toEqual(["Backend", "Not in a project"]);
  await unfiled.click();
  await expect(title(page)).toHaveText("Not in a project");
  await expect.poll(() => shown(page)).toEqual(["acme/docs#6", "acme/web#3", "acme/web#4", "acme/web#5"]);

  // A project now holds all of the web repository: three of the four are filed.
  const all = [BACKEND, pardProjectView("pp_9", "Whole web", ["acme/web"])];
  await answer(page, "fetch", { ...EMPTY_SNAPSHOT, pard_projects: all });
  await emit(page, "changed", { entity: "PardProjects", ids: ["pp_9"] });
  await expect(unfiled.locator(".sidebar-count")).toHaveText("1");
  await expect.poll(() => shown(page)).toEqual(["acme/docs#6"]);

  // And one for the docs: nothing is unfiled, so the entry goes while it is not the open scope.
  await projectIssues(page, "Backend").click();
  await answer(page, "fetch", { ...EMPTY_SNAPSHOT, pard_projects: [...all, pardProjectView("pp_10", "Docs", ["acme/docs"])] });
  await emit(page, "changed", { entity: "PardProjects", ids: ["pp_10"] });
  await expect(unfiled).toHaveCount(0);

  // A new issue nobody files brings it back.
  await answer(page, "fetch", { ...EMPTY_SNAPSHOT, issues: [inRepo(7, "acme/docs", "Fresh docs issue", ["new"])], pard_projects: [...all, pardProjectView("pp_10", "Docs", [["acme/docs", "docs"]])] });
  await emit(page, "changed", { entity: "PardProjects", ids: ["pp_10"] });
  await emit(page, "changed", { entity: "Issues", ids: ["I_7"] });
  await expect(unfiled).toBeVisible();
  await expect(unfiled.locator(".sidebar-count")).toHaveText("2");
});

test("Not in a project is absent with no project, and the section shows only a quiet New project", async ({ page }) => {
  await start(page, []);
  await expect(entry(page, "Not in a project")).toHaveCount(0);
  await expect(projectsNav(page).getByRole("heading", { name: "Projects" })).toBeVisible();
  // The heading's + and the quiet line, both named New project.
  await expect(projectsNav(page).getByRole("button", { name: "New project" })).toHaveCount(2);
  await expectHint(page, projectsNav(page).locator(".sidebar-add"), "New project");
  expect(await projectsNav(page).locator(".sidebar-add").evaluate((el) => [el.clientWidth, el.clientHeight])).toEqual([20, 20]);
  await projectsNav(page).locator(".sidebar-quiet").click();
  await expect(editor(page)).toBeVisible();
});

test("a project held by a repository that is no longer chosen shows checked, noted, and can only be removed", async ({ page }) => {
  const stale = pardProjectView("pp_1", "Legacy", ["acme/api", "old/gone"]);
  await start(page, [stale], {}, ["acme/api", "acme/web"]);
  await (await menuOf(page, "Legacy")).getByRole("menuitem", { name: "Edit" }).click();
  const dialog = editor(page);
  const gone = dialog.getByRole("checkbox", { name: /old\/gone/ });
  await expect(gone).toBeChecked();
  await expect(dialog.getByText("Not in Sources")).toBeVisible();
  // No mode to choose for it.
  await expect(dialog.getByRole("combobox", { name: "What goes in from old/gone" })).toHaveCount(0);
  await gone.click();
  await expect(dialog.getByText("old/gone")).toHaveCount(0);
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect.poll(() => saveCalls(page)).toEqual([
    { draft: { id: "pp_1", name: "Legacy", icon: "box", color: null, sources: [{ repo: "acme/api", label: null }] } },
  ]);
});

test("30 projects scroll inside the sidebar and the footer stays where it was", async ({ page }) => {
  const many = Array.from({ length: 30 }, (_, n) => pardProjectView(`pp_${n}`, `Project number ${n}`, ["acme/api"]));
  await start(page, many);
  const syncInfo = sidebar(page).getByRole("button", { name: "Sync status" });
  const footer = await syncInfo.boundingBox();
  const list = page.locator(".sidebar-project-list");
  expect(await list.evaluate((el) => el.scrollHeight > el.clientHeight)).toBe(true);
  // The list scrolls; the sidebar around it does not, so the footer is where it always is.
  expect(await sidebar(page).evaluate((el) => el.scrollHeight <= el.clientHeight)).toBe(true);
  await list.evaluate((el) => el.scrollTo(0, el.scrollHeight));
  await expect(entry(page, "Project number 29")).toBeInViewport();
  expect(await syncInfo.boundingBox()).toEqual(footer);
  await expect(syncInfo).toBeInViewport();
});

test("a long name is cut with an ellipsis in the sidebar and read whole in its tooltip", async ({ page }) => {
  const long = "A very long project name that cannot fit in the sidebar of the app";
  await start(page, [pardProjectView("pp_1", long, ["acme/api"])]);
  const label = entry(page, long).locator(".sidebar-label");
  expect(await label.evaluate((el) => el.scrollWidth > el.clientWidth)).toBe(true);
  // The tooltip starts with the whole name; the keys to the list and the board follow it.
  await expectHint(page, entry(page, long), new RegExp(`^${long}`));
  await expect(title(page)).toHaveText(long);
});

test("the name takes 80 characters and no more", async ({ page }) => {
  await start(page, []);
  await projectsNav(page).getByRole("button", { name: "New project" }).first().click();
  const name = editor(page).getByRole("textbox", { name: "Name" });
  await name.fill("x".repeat(100));
  expect((await name.inputValue()).length).toBe(80);
});

test("with no repository chosen the editor says where to choose them", async ({ page }) => {
  await start(page, []);
  await openSources(page);
  const options = page.getByRole("listbox", { name: "Sources" });
  await expect(options).toBeFocused();
  for (const repo of REPOS) await page.getByRole("option", { name: repo }).click();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("listbox", { name: "Sources" })).toHaveCount(0);
  await projectsNav(page).getByRole("button", { name: "New project" }).first().click();
  await expect(editor(page).getByRole("region", { name: "No repositories chosen" })).toBeVisible();
  await editor(page).getByRole("button", { name: "Choose repositories" }).click();
  await expect(editor(page)).toHaveCount(0);
  await expect(page.getByRole("listbox", { name: "Sources" })).toBeVisible();
});

test("the editor has a search over 8 repositories", async ({ page }) => {
  const repos = Array.from({ length: 9 }, (_, n) => `acme/repo-${n}`);
  await start(page, [], {}, repos);
  await projectsNav(page).getByRole("button", { name: "New project" }).first().click();
  const search = editor(page).getByRole("searchbox", { name: "Search repositories" });
  await expect(search).toBeVisible();
  await search.fill("repo-7");
  await expect(editor(page).getByRole("checkbox")).toHaveCount(1);
  await search.fill("zzz");
  await expect(editor(page).getByText("No repository matches.")).toBeVisible();
});

test("the narrowest window keeps the whole editor in reach", async ({ page }) => {
  await page.setViewportSize({ width: 800, height: 600 });
  await start(page, [BACKEND]);
  await expect(entry(page, "Backend")).toBeVisible();
  await projectsNav(page).getByRole("button", { name: "New project" }).first().click();
  const box = await editor(page).boundingBox();
  expect(box && box.x >= 0 && box.x + box.width <= 800 && box.y >= 0 && box.y + box.height <= 600).toBe(true);
  await expect(editor(page).getByRole("button", { name: "Save" })).toBeInViewport();
  await expect(sidebar(page).getByRole("button", { name: "Sync status" })).toBeInViewport();
});

/** A screenshot of a settled page: the mouse away, the fonts in, no fade or motion still running. */
async function settledShot(page: Page, path: string) {
  await page.mouse.move(1190, 790);
  await page.evaluate(() => document.fonts.ready.then(() => undefined));
  await page.evaluate(() => Promise.all(document.getAnimations().map((a) => a.finished.catch(() => undefined))).then(() => undefined));
  await snap(page, path);
}

test.describe("review screenshots", () => {
  test.use({ deviceScaleFactor: 2 });
  for (const theme of ["Pard Dark", "Pard Light"]) {
    const slug = theme === "Pard Dark" ? "dark" : "light";
    test(`sidebar, editor with labels and Sources in ${theme}`, async ({ page }) => {
      const many = [
        BACKEND,
        WEB,
        pardProjectView("pp_3", "Docs", ["acme/docs"], "Book"),
        pardProjectView("pp_4", "A very long project name that cannot fit", ["acme/api"], "Bug"),
      ];
      await start(page, many, { appearance: { theme, ui_font: null, mono_font: null, themes: [] } });
      await settledShot(page, `test-results/projects-sidebar-${slug}.png`);

      await (await menuOf(page, "Web")).getByRole("menuitem", { name: "Edit" }).click();
      const dialog = editor(page);
      await dialog.getByRole("checkbox", { name: "acme/api" }).check();
      await pickOption(dialog.getByRole("combobox", { name: "What goes in from acme/api" }), "Only some labels");
      await answer(page, "repo_issue_options", [{ ...WEB_LABELS, repo: "acme/api", labels: [{ name: "bug", color: "d73a4a" }] }]);
      await dialog.getByRole("button", { name: "Add a label from acme/api" }).click();
      await page.getByRole("dialog", { name: "Add a label from acme/api" }).getByRole("option", { name: "bug" }).click();
      await settledShot(page, `test-results/projects-editor-${slug}.png`);
      await page.keyboard.press("Escape");
      await page.getByRole("alertdialog").getByRole("button", { name: "Discard" }).click();

      await openSources(page);
      await expect(page.getByRole("listbox", { name: "Sources" })).toBeFocused();
      await settledShot(page, `test-results/projects-sources-${slug}.png`);
    });
  }
});

test("labels asked for one repository still arrive after another repository is narrowed", async ({ page }) => {
  await start(page, [], {
    repo_issue_options: byArg("repos", { "acme/api": deferred("api"), "acme/web": deferred("web") }),
  });
  await projectsNav(page).getByRole("button", { name: "New project" }).first().click();
  const dialog = editor(page);
  for (const repo of ["acme/api", "acme/web"]) {
    await dialog.getByRole("checkbox", { name: repo }).check();
    await pickOption(dialog.getByRole("combobox", { name: `What goes in from ${repo}` }), "Only some labels");
  }
  // The web answer comes first; the api answer, asked before web was narrowed, comes after it.
  await settle(page, "web", [{ repo: "acme/web", labels: [{ name: "web-only", color: "0075ca" }] }]);
  await settle(page, "api", [{ repo: "acme/api", labels: [{ name: "api-only", color: "d73a4a" }] }]);
  await dialog.getByRole("button", { name: "Add a label from acme/api" }).click();
  await expect(page.getByRole("dialog", { name: "Add a label from acme/api" }).getByRole("option")).toContainText(["api-only"]);
});

for (const [how, end] of [
  // Straight to the right, so it never crosses another project on its way out.
  ["let go outside the list", async (page: Page, y: number) => {
    await page.mouse.move(700, y, { steps: 6 });
    await expect(entry(page, "Backend"), "no line once outside").not.toHaveAttribute("data-drop", "before");
    await page.mouse.up();
  }],
  // Esc: the browser ends the drag where it is, with no drop.
  ["cancelled", async (page: Page) => {
    await entry(page, "Web").dispatchEvent("dragend");
    await page.mouse.up();
  }],
] as const) {
  test(`a drag ${how} saves nothing`, async ({ page }) => {
    await start(page, [BACKEND, WEB]);
    const target = await entry(page, "Backend").boundingBox();
    if (target === null) throw new Error("not on screen");
    await entry(page, "Web").hover();
    await page.mouse.down();
    await page.mouse.move(target.x + 40, target.y + 4, { steps: 6 });
    await expect(entry(page, "Backend")).toHaveAttribute("data-drop", "before");
    await end(page, target.y + 4);
    await expect(entry(page, "Backend")).not.toHaveAttribute("data-drop", "before");
    expect(await calls(page, "reorder_pard_projects")).toEqual([]);
    await expect(projectsNav(page).locator("[data-project] .sidebar-label")).toHaveText(["Backend", "Web"]);
  });
}

test("an empty project and an empty Not in a project say so in plain words", async ({ page }) => {
  const docs = pardProjectView("pp_docs", "Docs", ["acme/docs"]);
  await start(page, [BACKEND, docs], {
    snapshot: { ...EMPTY_SNAPSHOT, issues: [ISSUES[0], ISSUES[5]], pard_projects: [BACKEND, docs] },
    sources: { repos: [...REPOS, "acme/empty"] },
  });
  // Past the first read, an empty list is empty.
  await emit(page, "sync-status", { rest_requests: 1, graphql_points: 0, failures: [] });
  const empty = pardProjectView("pp_empty", "Empty", ["acme/empty"]);
  await answer(page, "fetch", { ...EMPTY_SNAPSHOT, pard_projects: [BACKEND, docs, empty] });
  await emit(page, "changed", { entity: "PardProjects", ids: ["pp_empty"] });
  await projectIssues(page, "Empty").click();
  await expect(page.getByRole("region", { name: "No issues" })).toContainText("No issue in this project yet.");
});

test("Not in a project, once nothing is left in it, says every issue is in a project", async ({ page }) => {
  await start(page, [BACKEND], {
    snapshot: { ...EMPTY_SNAPSHOT, issues: [ISSUES[0], ISSUES[5]], pard_projects: [BACKEND] },
  });
  await emit(page, "sync-status", { rest_requests: 1, graphql_points: 0, failures: [] });
  await entry(page, "Not in a project").click();
  await expect.poll(() => shown(page)).toEqual(["acme/docs#6"]);
  // Its own drawing (the dashed box), not the cube of a new project.
  const drawn = await entry(page, "Not in a project").locator("svg path").evaluateAll((paths) => paths.map((p) => p.getAttribute("d")));
  expect(drawn).toEqual([...UNFILED_DRAWING.paths]);
  expect(drawn).not.toEqual([...KEYLINE.box.paths]);
  await answer(page, "fetch", { ...EMPTY_SNAPSHOT, pard_projects: [BACKEND, pardProjectView("pp_docs", "Docs", ["acme/docs"])] });
  await emit(page, "changed", { entity: "PardProjects", ids: ["pp_docs"] });
  await expect(page.getByRole("region", { name: "No issues" })).toContainText("Every issue is in a project.");
});

test("one sidebar entry is lit at a time: on Sources none, behind a dialog none is brighter than the rest", async ({ page }) => {
  await start(page, [BACKEND, WEB]);
  // Settled, with the mouse away: the lit one is the current page, and no other.
  const lit = () =>
    page.evaluate(() =>
      [...document.querySelectorAll<HTMLElement>(".sidebar-item")]
        .filter((el) => getComputedStyle(el).backgroundColor !== "rgba(0, 0, 0, 0)")
        .map((el) => el.textContent),
    );
  await openSources(page);
  await expect(page.getByRole("listbox", { name: "Sources" })).toBeFocused();
  await page.mouse.move(900, 700);
  await expect.poll(lit).toEqual([]);

  await page.getByRole("button", { name: "Back", exact: true }).click();
  await (await menuOf(page, "Backend")).getByRole("menuitem", { name: "Edit" }).click();
  await page.mouse.move(900, 700);
  await expect.poll(lit).toEqual(["Issues"]);
  // The dialog holds the keys and the sidebar: everything in the sidebar is disabled.
  const enabled = await page.evaluate(() =>
    [...document.querySelectorAll<HTMLButtonElement>(".sidebar-item:not(.soon)")].filter((el) => !el.disabled).map((el) => el.textContent),
  );
  expect(enabled).toEqual([]);
});

test("a project that disappears under its open editor leaves the editor as it was, and Save says why and offers a new project", async ({ page }) => {
  await start(page, [BACKEND, WEB], { save_pard_project: refused("not-found", "That project does not exist anymore.") });
  await (await menuOf(page, "Web")).getByRole("menuitem", { name: "Edit" }).click();
  const dialog = editor(page);
  await dialog.getByRole("textbox", { name: "Name" }).fill("Web renamed");
  // A sync removes the project while its editor is open.
  await answer(page, "fetch", { ...EMPTY_SNAPSHOT, pard_projects: [BACKEND] });
  await emit(page, "changed", { entity: "PardProjects", ids: ["pp_2"] });
  await expect(entry(page, "Web")).toHaveCount(0);
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole("textbox", { name: "Name" })).toHaveValue("Web renamed");
  await expect(dialog.getByRole("checkbox", { name: "acme/web" })).toBeChecked();
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect(dialog.getByRole("alert")).toContainText("This project was deleted on another computer.");
  await expect(dialog.getByRole("button", { name: "Save as a new project" })).toBeVisible();
  expect((await saveCalls(page)).length).toBe(1);
  // Cancel asks (it has changes), and leaving gives the app back.
  await page.keyboard.press("Escape");
  await page.getByRole("alertdialog", { name: "Discard your changes?" }).getByRole("button", { name: "Discard" }).click();
  await expect(dialog).toHaveCount(0);
  await expect(entry(page, "Backend")).toBeEnabled();
  await expect(sidebar(page).getByRole("button", { name: "pard menu" })).toBeEnabled();
});

test("the delete question closes by itself when the project is already gone", async ({ page }) => {
  await start(page, [BACKEND, WEB]);
  await (await menuOf(page, "Web")).getByRole("menuitem", { name: "Delete" }).click();
  const ask = page.getByRole("alertdialog", { name: "Delete Web?" });
  await expect(ask).toBeVisible();
  await answer(page, "fetch", { ...EMPTY_SNAPSHOT, pard_projects: [BACKEND] });
  await emit(page, "changed", { entity: "PardProjects", ids: ["pp_2"] });
  await expect(ask).toHaveCount(0);
  expect(await calls(page, "delete_pard_project")).toEqual([]);
  await expect(entry(page, "Backend")).toBeEnabled();
});
